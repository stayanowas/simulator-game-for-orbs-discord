//! Protocole IPC local. Chaque trame binaire contient une opération, une
//! longueur en octets puis les données. Le lecteur ne conserve aucun message.

use super::desktop;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr, thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::ERROR_NO_DATA,
    System::Pipes::{PIPE_NOWAIT, SetNamedPipeHandleState},
};

const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
const MAX_SIZE: usize = 1 << 20;
const ACTIVITY: &str = "SET_ACTIVITY";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

/// Plusieurs lectures peuvent être nécessaires. Toute la réponse, y compris les
/// signaux de maintien de connexion, consomme le même délai.
fn receive(source: &mut impl Read, buffer: &mut [u8], until: Instant) -> io::Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "Discord n’a pas répondu à temps.",
            ));
        };
        match source.read(&mut buffer[filled..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "Canal Discord fermé.",
                ));
            }
            Ok(bytes) => filled += bytes,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error)
                if error.raw_os_error() == Some(ERROR_NO_DATA as i32)
                    || error.kind() == ErrorKind::WouldBlock =>
            {
                thread::sleep(left.min(Duration::from_millis(10)));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn read_message(source: &mut impl Read, until: Instant) -> io::Result<(u32, Vec<u8>)> {
    let mut words = [0; 8];
    receive(source, &mut words, until)?;
    let [a, b, c, d, e, f, g, h] = words;
    let operation = u32::from_le_bytes([a, b, c, d]);
    let bytes = u32::from_le_bytes([e, f, g, h]) as usize;
    if bytes > MAX_SIZE {
        return Err(invalid("Réponse Discord trop volumineuse."));
    }
    let mut data = vec![0; bytes];
    receive(source, &mut data, until)?;
    Ok((operation, data))
}

fn send(target: &mut impl Write, opcode: u32, data: &[u8]) -> io::Result<()> {
    if data.len() > MAX_SIZE {
        return Err(invalid("Message trop volumineux."));
    }
    let packet = [
        &opcode.to_le_bytes()[..],
        &(data.len() as u32).to_le_bytes(),
        data,
    ]
    .concat();
    target.write_all(&packet)
}

enum Expected<'a> {
    Ready,
    Activity(&'a str),
}

impl Expected<'_> {
    fn accepts(&self, frame: &Value) -> bool {
        match self {
            Self::Ready => frame["evt"] == "READY",
            Self::Activity(nonce) => frame["nonce"] == *nonce && frame["cmd"] == ACTIVITY,
        }
    }

    fn unrelated_error(&self, frame: &Value) -> bool {
        matches!(self, Self::Activity(nonce) if frame["nonce"].as_str().is_some_and(|id| id != *nonce))
    }
}

fn rejected(response: &Value, closed: bool) -> io::Error {
    let reason = response["data"]["message"]
        .as_str()
        .or_else(|| response["message"].as_str())
        .unwrap_or("Connexion Discord interrompue.");
    if reason.eq_ignore_ascii_case("invalid client id") {
        return io::Error::new(
            ErrorKind::InvalidInput,
            "ID d’application Discord invalide.",
        );
    }
    let kind = if closed {
        ErrorKind::BrokenPipe
    } else {
        ErrorKind::InvalidInput
    };
    io::Error::new(kind, reason.chars().take(256).collect::<String>())
}

fn wait_for(
    stream: &mut (impl Read + Write),
    expected: Expected<'_>,
    deadline: Instant,
) -> io::Result<()> {
    loop {
        let (opcode, data) = read_message(stream, deadline)?;
        match opcode {
            PING => send(stream, PONG, &data)?,
            PONG => (),
            FRAME | CLOSE => {
                if opcode == CLOSE && data.is_empty() {
                    return Err(rejected(&Value::Null, true));
                }
                let body: Value = serde_json::from_slice(&data)?;
                if opcode == CLOSE {
                    return Err(rejected(&body, true));
                }
                if body["evt"] == "ERROR" {
                    if expected.unrelated_error(&body) {
                        continue;
                    }
                    return Err(rejected(&body, false));
                }
                if expected.accepts(&body) {
                    return Ok(());
                }
            }
            _ => return Err(invalid("Trame Discord inconnue.")),
        }
    }
}

/// Seul le fil de la présence possède ce canal. Le mode non bloquant garantit
/// que l’absence de réponse ne fige pas les lectures.
pub(super) struct Pipe(File);

impl Pipe {
    fn open(channel: &str, id: &str, deadline: Instant) -> io::Result<Self> {
        let path = format!("{}{channel}", desktop::PIPE_DIRECTORY);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(0) // SECURITY_ANONYMOUS
            .open(path)?;
        // SAFETY: le fichier reste ouvert durant l’appel. Les deux options de
        // mise en mémoire tampon ne s’appliquent pas à un tube sur ce PC.
        let result = unsafe {
            SetNamedPipeHandleState(file.as_raw_handle(), &PIPE_NOWAIT, ptr::null(), ptr::null())
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        let init = serde_json::to_vec(&json!({"v": 1, "client_id": id}))?;
        send(&mut file, HELLO, &init)?;
        wait_for(&mut file, Expected::Ready, deadline)?;
        Ok(Self(file))
    }

    pub(super) fn connect(id: &str) -> io::Result<Self> {
        let limit = Instant::now() + Duration::from_secs(6);
        let mut last = io::Error::new(
            ErrorKind::NotFound,
            "Ouvre Discord pour Windows et réessaie.",
        );
        for channel in desktop::channels() {
            let now = Instant::now();
            if now >= limit {
                break;
            }
            let deadline = limit.min(now + Duration::from_secs(3));
            match Self::open(&channel, id, deadline) {
                Err(error) if error.kind() != ErrorKind::InvalidInput => last = error,
                result => return result,
            }
        }
        Err(last)
    }

    pub(super) fn publish(&mut self, activity: &Value) -> io::Result<()> {
        let token = Uuid::new_v4().to_string();
        let data = serde_json::to_vec(&json!({
            "cmd": ACTIVITY,
            "nonce": token,
            "args": {"pid": std::process::id(), "activity": activity},
        }))?;
        send(&mut self.0, FRAME, &data)?;
        let seconds = if activity.is_null() { 1 } else { 4 };
        let until = Instant::now() + Duration::from_secs(seconds);
        wait_for(&mut self.0, Expected::Activity(&token), until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // Un duplex local force les lectures partielles. Aucun appel à Discord.
    #[derive(Default)]
    struct Mock {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Mock {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let n = 3.min(buffer.len());
            self.input.read(&mut buffer[..n])
        }
    }
    impl Write for Mock {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.output.write(data)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Mock {
        fn push(&mut self, opcode: u32, data: &[u8]) {
            send(self.input.get_mut(), opcode, data).unwrap();
        }
        fn expect(&mut self, reply: Expected<'_>) -> io::Result<()> {
            wait_for(self, reply, Instant::now() + Duration::from_secs(1))
        }
    }

    #[test]
    fn pings_and_other_replies_do_not_consume_a_response() {
        let mut mock = Mock::default();
        mock.push(FRAME, br#"{"evt":"READY"}"#);
        mock.push(FRAME, br#"{"cmd":"SET_ACTIVITY","nonce":"1"}"#);
        mock.push(PING, b"abc");
        mock.push(FRAME, br#"{"evt":"ERROR","nonce":"1"}"#);
        mock.push(FRAME, br#"{"cmd":"SET_ACTIVITY","nonce":"42"}"#);
        mock.expect(Expected::Activity("42")).unwrap();
        assert_eq!(mock.output, b"\x04\0\0\0\x03\0\0\0abc");
    }

    #[test]
    fn aborts_oversized_truncated_and_expired_messages() {
        let mut mock = Mock {
            input: Cursor::new(vec![1, 0, 0, 0, 255, 255, 255, 255]),
            ..Mock::default()
        };
        assert_eq!(
            mock.expect(Expected::Ready).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            mock.expect(Expected::Ready).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
        let expired = Instant::now() - Duration::from_secs(1);
        assert_eq!(
            read_message(&mut mock, expired).unwrap_err().kind(),
            ErrorKind::TimedOut
        );
    }

    #[test]
    fn distinguishes_refusal_from_a_lost_connection() {
        let mut mock = Mock::default();
        mock.push(CLOSE, br#"{"message":"Invalid Client ID"}"#);
        mock.push(CLOSE, b"");
        assert_eq!(
            mock.expect(Expected::Ready).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            mock.expect(Expected::Ready).unwrap_err().kind(),
            ErrorKind::BrokenPipe
        );
    }
}
