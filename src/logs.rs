use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::broadcast;
use tracing_subscriber::fmt::MakeWriter;

const MAX_LOG_BYTES: usize = 5 * 1024 * 1024;
const LOG_CHANNEL_CAPACITY: usize = 1024;

#[derive(Clone)]
pub struct LogState {
    buffer: Arc<Mutex<LogBuffer>>,
    sender: broadcast::Sender<String>,
    console_enabled: Arc<AtomicBool>,
}

#[derive(Default)]
struct LogBuffer {
    bytes: VecDeque<u8>,
    len: usize,
}

impl LogBuffer {
    fn push(&mut self, data: &[u8]) {
        for byte in data {
            self.bytes.push_back(*byte);
        }
        self.len = self.len.saturating_add(data.len());
        while self.len > MAX_LOG_BYTES {
            if let Some(_byte) = self.bytes.pop_front() {
                self.len = self.len.saturating_sub(1);
            } else {
                break;
            }
        }
    }

    fn tail(&self, max_bytes: usize) -> Vec<u8> {
        let available = self.len.min(max_bytes);
        let start = self.len.saturating_sub(available);
        self.bytes.iter().skip(start).copied().collect()
    }
}

static LOG_STATE: OnceLock<LogState> = OnceLock::new();

pub fn init(console_enabled: bool) -> LogMakeWriter {
    let (sender, _) = broadcast::channel(LOG_CHANNEL_CAPACITY);
    let state = LogState {
        buffer: Arc::new(Mutex::new(LogBuffer::default())),
        sender,
        console_enabled: Arc::new(AtomicBool::new(console_enabled)),
    };
    let _ = LOG_STATE.set(state);
    LogMakeWriter
}

pub fn set_console_enabled(enabled: bool) {
    if let Some(state) = LOG_STATE.get() {
        state.console_enabled.store(enabled, Ordering::Relaxed);
    }
}

pub fn subscribe() -> broadcast::Receiver<String> {
    LOG_STATE
        .get()
        .expect("log state not initialized")
        .sender
        .subscribe()
}

pub fn tail(max_bytes: usize) -> String {
    let state = LOG_STATE.get().expect("log state not initialized");
    let buffer = state.buffer.lock().unwrap();
    let bytes = buffer.tail(max_bytes);
    String::from_utf8_lossy(&bytes).to_string()
}

#[derive(Clone, Copy)]
pub struct LogMakeWriter;

impl<'a> MakeWriter<'a> for LogMakeWriter {
    type Writer = LogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LogWriter
    }
}

pub struct LogWriter;

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(state) = LOG_STATE.get() {
            if state.console_enabled.load(Ordering::Relaxed) {
                let _ = io::stderr().write_all(buf);
            }
            {
                let mut buffer = state.buffer.lock().unwrap();
                buffer.push(buf);
            }
            let text = String::from_utf8_lossy(buf).to_string();
            let _ = state.sender.send(text);
        } else {
            let _ = io::stderr().write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(state) = LOG_STATE.get() {
            if state.console_enabled.load(Ordering::Relaxed) {
                io::stderr().flush()?;
            }
        }
        Ok(())
    }
}
