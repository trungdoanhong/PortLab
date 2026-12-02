//! A small AT-command modem.
//!
//! Commands end with CR (LF is accepted and ignored). Replies use the usual
//! modem framing: `\r\n<info>\r\n` lines followed by `\r\nOK\r\n` or
//! `\r\nERROR\r\n`. Echo is off by default; `ATE1` turns it on.

use crate::responder::Responder;

pub const VERSION: &str = "AT version:2.4.0.0(PortLab vdev)";

/// Longest command line accepted before the buffer is discarded.
const MAX_LINE: usize = 512;

#[derive(Debug)]
pub struct AtModem {
    line: Vec<u8>,
    echo: bool,
    csq: u8,
}

impl Default for AtModem {
    fn default() -> Self {
        Self::new()
    }
}

impl AtModem {
    pub fn new() -> Self {
        Self {
            line: Vec::new(),
            echo: false,
            csq: 23,
        }
    }

    /// Execute one command line (without the terminator) and return the reply.
    pub fn execute(&mut self, cmd: &str) -> String {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return String::new();
        }
        let upper = cmd.to_ascii_uppercase();
        let info: Result<Vec<String>, ()> = match upper.as_str() {
            "AT" => Ok(vec![]),
            "ATI" | "ATI0" => Ok(vec![
                "PortLab Virtual Modem".into(),
                "Model: VDEV-AT1".into(),
                "Revision: 1.0".into(),
            ]),
            "AT+GMR" => Ok(vec![
                VERSION.into(),
                "SDK version:v3.4".into(),
                "compile time:Dec  2 2026".into(),
            ]),
            "AT+CSQ" => {
                // Drift a little so repeated polls look alive.
                self.csq = if self.csq >= 27 { 19 } else { self.csq + 1 };
                Ok(vec![format!("+CSQ: {},0", self.csq)])
            }
            "AT+CSQ=?" => Ok(vec!["+CSQ: (0-31,99),(0-7,99)".into()]),
            "ATE0" => {
                self.echo = false;
                Ok(vec![])
            }
            "ATE1" => {
                self.echo = true;
                Ok(vec![])
            }
            "ATZ" | "AT+RST" | "AT&F" => {
                self.echo = false;
                Ok(vec![])
            }
            "AT+CGMI" => Ok(vec!["PortLab".into()]),
            "AT+CGMM" => Ok(vec!["VDEV-AT1".into()]),
            "AT+CGSN" => Ok(vec!["860000000000001".into()]),
            _ => Err(()),
        };
        let mut out = String::new();
        match info {
            Ok(lines) => {
                for l in lines {
                    out.push_str("\r\n");
                    out.push_str(&l);
                    out.push_str("\r\n");
                }
                out.push_str("\r\nOK\r\n");
            }
            Err(()) => out.push_str("\r\nERROR\r\n"),
        }
        out
    }
}

impl Responder for AtModem {
    fn on_data(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in input {
            match b {
                b'\r' => {
                    if self.echo {
                        out.push(b'\r');
                    }
                    let line = String::from_utf8_lossy(&self.line).into_owned();
                    self.line.clear();
                    out.extend_from_slice(self.execute(&line).as_bytes());
                }
                // LF after CR (or alone) is ignored, as on real modems.
                b'\n' => {}
                // Backspace edits the line.
                0x08 | 0x7f => {
                    self.line.pop();
                    if self.echo {
                        out.push(b);
                    }
                }
                _ => {
                    if self.echo {
                        out.push(b);
                    }
                    self.line.push(b);
                    if self.line.len() > MAX_LINE {
                        self.line.clear();
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut AtModem, s: &str) -> String {
        String::from_utf8(m.on_data(s.as_bytes())).unwrap()
    }

    #[test]
    fn at_ok() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "AT\r\n"), "\r\nOK\r\n");
        assert_eq!(run(&mut m, "at\r"), "\r\nOK\r\n");
    }

    #[test]
    fn unknown_is_error() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "AT+FOO\r\n"), "\r\nERROR\r\n");
        assert_eq!(run(&mut m, "hello\r"), "\r\nERROR\r\n");
    }

    #[test]
    fn gmr_reports_version() {
        let mut m = AtModem::new();
        let r = run(&mut m, "AT+GMR\r\n");
        assert!(r.starts_with(&format!("\r\n{VERSION}\r\n")));
        assert!(r.ends_with("\r\nOK\r\n"));
    }

    #[test]
    fn ati_and_csq() {
        let mut m = AtModem::new();
        assert!(run(&mut m, "ATI\r\n").contains("PortLab Virtual Modem"));
        let r = run(&mut m, "AT+CSQ\r\n");
        assert!(r.starts_with("\r\n+CSQ: "), "{r:?}");
        assert!(r.ends_with(",0\r\n\r\nOK\r\n"), "{r:?}");
    }

    #[test]
    fn split_across_chunks_and_multiple_commands() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "A"), "");
        assert_eq!(run(&mut m, "T"), "");
        assert_eq!(
            run(&mut m, "\r\nAT\r\nAT+X\r\n"),
            "\r\nOK\r\n\r\nOK\r\n\r\nERROR\r\n"
        );
    }

    #[test]
    fn empty_lines_ignored() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "\r\n\r\n"), "");
    }

    #[test]
    fn echo_toggle() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "ATE1\r"), "\r\nOK\r\n");
        assert_eq!(run(&mut m, "AT\r"), "AT\r\r\nOK\r\n");
        assert_eq!(run(&mut m, "ATE0\r"), "ATE0\r\r\nOK\r\n");
        assert_eq!(run(&mut m, "AT\r"), "\r\nOK\r\n");
    }

    #[test]
    fn backspace_edits_line() {
        let mut m = AtModem::new();
        assert_eq!(run(&mut m, "ATX\x08\r"), "\r\nOK\r\n");
    }
}
