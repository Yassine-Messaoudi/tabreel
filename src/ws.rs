//! A minimal WebSocket client, only for talking to our own browser on this computer.
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct Socket {
    stream: TcpStream,
    /// Bytes received but not used yet.
    buffer: Vec<u8>,
    /// The pieces of a message that is still arriving.
    message: Vec<u8>,
}

impl Socket {
    pub fn connect(port: u16, path: &str) -> Result<Self, String> {
        let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        stream.set_nodelay(true).and_then(|()| stream.set_read_timeout(Some(Duration::from_millis(200)))).map_err(|e| e.to_string())?;
        let mut socket = Socket { stream, buffer: vec![], message: vec![] };
        let hello = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGFicmVlbC1sb2NhbC1vbg==\r\nSec-WebSocket-Version: 13\r\n\r\n");
        socket.stream.write_all(hello.as_bytes()).map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(i) = socket.buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                let head: Vec<u8> = socket.buffer.drain(..i + 4).collect();
                return if head.starts_with(b"HTTP/1.1 101") { Ok(socket) } else { Err("it refused the connection".into()) };
            }
            if Instant::now() > end {
                return Err("it did not answer".into());
            }
            socket.fill()?;
        }
    }

    pub fn send(&mut self, text: &str) -> Result<(), String> {
        self.send_frame(1, text.as_bytes())
    }

    fn send_frame(&mut self, kind: u8, data: &[u8]) -> Result<(), String> {
        // Clients must mask what they send. The mask protects proxies on the
        // open internet; this connection never leaves the computer.
        const MASK: [u8; 4] = [0x5a, 0x13, 0xc7, 0x2e];
        let mut frame = vec![0x80 | kind];
        match data.len() {
            n @ 0..=125 => frame.push(0x80 | n as u8),
            n @ 126..=65535 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend(MASK);
        frame.extend(data.iter().zip(MASK.iter().cycle()).map(|(b, m)| b ^ m));
        self.stream.write_all(&frame).map_err(|e| e.to_string())
    }

    /// The next message, or None if nothing complete arrived within a moment.
    pub fn read(&mut self) -> Result<Option<String>, String> {
        loop {
            while let Some((last, kind, data)) = take_frame(&mut self.buffer) {
                match kind {
                    8 => return Err("the browser closed the connection".into()),
                    9 => self.send_frame(10, &data)?,
                    10 => {}
                    _ => {
                        self.message.extend(data);
                        if last {
                            return String::from_utf8(std::mem::take(&mut self.message)).map(Some).map_err(|e| e.to_string());
                        }
                    }
                }
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    /// Reads whatever is there. False means nothing came in time.
    fn fill(&mut self) -> Result<bool, String> {
        let mut chunk = [0; 65536];
        match self.stream.read(&mut chunk) {
            Ok(0) => Err("the browser closed the connection".into()),
            Ok(n) => {
                self.buffer.extend(&chunk[..n]);
                Ok(true)
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Removes one whole frame from the buffer: (is last piece, kind, data).
fn take_frame(buffer: &mut Vec<u8>) -> Option<(bool, u8, Vec<u8>)> {
    let (first, second) = (*buffer.first()?, *buffer.get(1)?);
    let (head, len): (usize, usize) = match second & 0x7f {
        126 => (4, u16::from_be_bytes(buffer.get(2..4)?.try_into().ok()?) as usize),
        127 => (10, u64::from_be_bytes(buffer.get(2..10)?.try_into().ok()?) as usize),
        n => (2, n as usize),
    };
    let end = head.checked_add(len)?;
    if buffer.len() < end {
        return None;
    }
    let data = buffer[head..end].to_vec();
    buffer.drain(..end);
    Some((first & 0x80 != 0, first & 0x0f, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_arrive_in_pieces() {
        let mut long = vec![0x81, 126, 0x01, 0x00];
        long.extend([b'x'; 256]);
        let mut buffer = long[..100].to_vec();
        assert!(take_frame(&mut buffer).is_none());
        buffer.extend(&long[100..]);
        buffer.extend([0x01, 2, b'h', b'i']);
        assert_eq!(take_frame(&mut buffer).unwrap().2.len(), 256);
        assert_eq!(take_frame(&mut buffer).unwrap(), (false, 1, b"hi".to_vec()));
        assert!(buffer.is_empty());
    }
}
