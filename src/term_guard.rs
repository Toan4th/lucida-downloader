use termios::{Termios, tcsetattr, TCSANOW, ECHO, ICANON, VMIN, VTIME};
use std::io::Read;
use std::os::fd::AsRawFd;

pub struct TerminalGuard {
    original: Termios,
    fd: i32,
}

impl TerminalGuard {
    pub fn new() -> Option<Self> {
        let fd = std::io::stdin().as_raw_fd();
        let mut termios = Termios::from_fd(fd).ok()?;
        let original = termios.clone();
        
        termios.c_lflag &= !(ECHO | ICANON);
        termios.c_cc[VMIN] = 0;
        termios.c_cc[VTIME] = 0;
        
        tcsetattr(fd, TCSANOW, &termios).ok()?;
        Some(Self { original, fd })
    }

    pub fn drain() {
        let mut buf = [0u8; 1024];
        let mut stdin = std::io::stdin();
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 { break; }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        Self::drain();
        let _ = tcsetattr(self.fd, TCSANOW, &self.original);
    }
}
