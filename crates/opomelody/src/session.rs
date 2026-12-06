//! An OPO session over RFCOMM: handshake, request/response matching, notifications.
//!
//! A background task reads the socket. It answers the earbuds' time requests itself,
//! forwards responses to the pending request and broadcasts notifications.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bluer::Address;
use bluer::rfcomm::stream::OwnedWriteHalf;
use bluer::rfcomm::{SocketAddr, Stream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::buds4::{AncState, Battery, EqPreset};
use crate::frame::{Decoder, Frame};
use crate::protocol::*;
use crate::{Error, Result};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
const BUSY_RETRIES: u32 = 5;
const BUSY_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Payloads sent by the official app during its handshake.
const SUBSCRIPTION_PAYLOAD: [u8; 10] = [0x09, 0xf1, 0xf2, 0xf3, 0x01, 0x02, 0x03, 0x04, 0x08, 0x0b];

/// Unsolicited events sent by the earbuds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notification {
    GameMode(bool),
    Anc(AncState),
    Battery(Battery),
    EqPreset(EqPreset),
    Other { code: u16, payload: Vec<u8> },
}

impl Notification {
    fn parse(frame: &Frame) -> Self {
        let p = &frame.payload;
        match frame.code {
            NOTIFICATION if p.len() >= 2 && p[0] == 0x05 => Notification::GameMode(p[1] == 1),
            NOTIFICATION if p.len() >= 5 && p[..3] == [0x03, 0x01, 0x01] => {
                Notification::Anc(AncState::from_code(u16::from_le_bytes([p[3], p[4]])))
            }
            NOTIFICATION if p.first() == Some(&0x01) => match Battery::parse(&p[1..]) {
                Some(b) => Notification::Battery(b),
                None => Notification::Other { code: frame.code, payload: p.clone() },
            },
            EQ_NOTIFICATION if !p.is_empty() => Notification::EqPreset(EqPreset::from_code(p[0])),
            _ => Notification::Other { code: frame.code, payload: p.clone() },
        }
    }
}

pub struct Session {
    writer: Arc<Mutex<OwnedWriteHalf>>,
    responses: mpsc::UnboundedReceiver<Frame>,
    events: broadcast::Sender<Notification>,
    seq: u8,
    reader: JoinHandle<()>,
    /// Its sender lives in the reader task: dropped when the connection ends.
    alive: watch::Receiver<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Session {
    /// Connects to `addr` on RFCOMM `channel` and performs the handshake of the official app.
    pub async fn connect(addr: Address, channel: u8) -> Result<Self> {
        let stream = connect_stream(addr, channel).await?;
        let (mut read_half, write_half) = stream.into_split();
        let writer = Arc::new(Mutex::new(write_half));
        let (resp_tx, responses) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(64);
        let (alive_tx, alive) = watch::channel(());

        let reader_writer = writer.clone();
        let reader_events = events.clone();
        let reader = tokio::spawn(async move {
            let _alive = alive_tx;
            let mut decoder = Decoder::default();
            let mut buf = [0u8; 1024];
            loop {
                let n = match read_half.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                decoder.push(&buf[..n]);
                while let Some(frame) = decoder.next_frame() {
                    log::debug!("RX 0x{:04X} seq={} [{}]", frame.code, frame.seq, hex(&frame.payload));
                    if frame.code == TIME_REQ {
                        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                        let mut payload = vec![0u8];
                        payload.extend_from_slice(&(now as u32).to_le_bytes());
                        let answer = Frame::new(TIME_RET, frame.seq, payload).encode();
                        let _ = reader_writer.lock().await.write_all(&answer).await;
                    } else if frame.is_response() {
                        if resp_tx.send(frame).is_err() {
                            return;
                        }
                    } else {
                        let _ = reader_events.send(Notification::parse(&frame));
                    }
                }
            }
            log::debug!("RFCOMM reader stopped");
        });

        let mut session = Session { writer, responses, events, seq: 1, reader, alive };
        session.request(HELLO, &[]).await?;
        session.request(SUBSCRIPTION_LIST_REQ, &[]).await?;
        session.request(SUBSCRIPTION_SET, &SUBSCRIPTION_PAYLOAD).await?;
        Ok(session)
    }

    /// Receiver for the earbuds' unsolicited notifications.
    pub fn notifications(&self) -> broadcast::Receiver<Notification> {
        self.events.subscribe()
    }

    /// Resolves when the RFCOMM connection ends. The future does not borrow the session.
    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut alive = self.alive.clone();
        async move { while alive.changed().await.is_ok() {} }
    }

    /// Sends a frame and waits for its response (same code with the response bit, same sequence).
    pub(crate) async fn request(&mut self, code: u16, payload: &[u8]) -> Result<Frame> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let frame = Frame::new(code, seq, payload.to_vec());
        log::debug!("TX 0x{code:04X} seq={seq} [{}]", hex(payload));
        self.writer.lock().await.write_all(&frame.encode()).await?;
        let expected = code | RESPONSE_BIT;
        let deadline = tokio::time::Instant::now() + RESPONSE_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match timeout(left, self.responses.recv()).await {
                Err(_) => return Err(Error::Timeout(format!("answer to 0x{code:04X}"))),
                Ok(None) => return Err(Error::ConnectionClosed),
                Ok(Some(resp)) if resp.code == expected && resp.seq == seq => return Ok(resp),
                Ok(Some(resp)) => log::debug!("ignoring stray response 0x{:04X} seq={}", resp.code, resp.seq),
            }
        }
    }

    /// Like [`request`](Self::request), but fails unless the first payload byte (status) is 0.
    /// Returns the payload after the status byte.
    pub(crate) async fn request_ok(&mut self, code: u16, payload: &[u8]) -> Result<Vec<u8>> {
        let resp = self.request(code, payload).await?;
        match resp.payload.first() {
            Some(0) => Ok(resp.payload[1..].to_vec()),
            Some(&status) => Err(Error::Rejected { code, status }),
            None => Err(Error::Protocol(format!("empty answer to 0x{code:04X}"))),
        }
    }
}

/// Opens the RFCOMM stream. Right after a previous session closed, the kernel may still hold
/// the channel and answer EBUSY for a short while: retry a few times before giving up.
async fn connect_stream(addr: Address, channel: u8) -> Result<Stream> {
    let mut attempt = 1;
    loop {
        let result = timeout(CONNECT_TIMEOUT, Stream::connect(SocketAddr::new(addr, channel)))
            .await
            .map_err(|_| Error::Timeout("RFCOMM connection".into()))?;
        match result {
            Ok(stream) => return Ok(stream),
            Err(e) if e.kind() == std::io::ErrorKind::ResourceBusy && attempt < BUSY_RETRIES => {
                log::debug!("RFCOMM channel busy, retrying ({attempt}/{BUSY_RETRIES})");
                attempt += 1;
                tokio::time::sleep(BUSY_RETRY_DELAY).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}
