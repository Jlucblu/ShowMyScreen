//! An encoder in a thread of its own: a driver that hangs cannot be interrupted, only no longer waited for.
use super::linux_h264::{Encoded, RefEncoder};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A picture and what the session has asked for since the last one.
pub struct Job {
    pub yuv: Vec<u8>,
    pub ms: i64,
    pub kbps: u32,
    pub shown: Vec<i64>,
    pub key: bool,
    pub recovery: bool,
}

impl Job {
    pub fn encode(&self, e: &mut dyn RefEncoder) -> Option<Encoded> {
        for &t in &self.shown {
            e.ack(t);
        }
        if self.recovery {
            e.request_recovery();
        }
        if self.key {
            e.request_keyframe();
        }
        e.encode(&self.yuv, self.ms)
    }
}

/// What the encoder said to a job.
pub struct Done {
    pub frame: Option<Encoded>,
    pub config: Option<(Vec<u8>, Vec<u8>)>,
    pub can_recover: bool,
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    /// It said no.
    Failed,
    /// It has said nothing in the time it has.
    Silent,
}

pub struct Guarded {
    jobs: Option<Sender<Job>>,
    done: Receiver<Option<Done>>, // the first: whether it was made
    left: Arc<AtomicBool>,
    limit: Duration,
}

impl Guarded {
    /// make and everything after it run in the new thread; back runs there too when an encoder that was left alone has
    /// answered after all and is closed. Also returned: what went wrong while it was made.
    pub fn start(
        make: impl FnOnce() -> Option<Box<dyn RefEncoder>> + Send + 'static,
        kbps: u32,
        to_make: Duration,
        limit: Duration,
        back: impl FnOnce() + Send + 'static,
    ) -> (Guarded, Option<Fault>) {
        let (jobs, work) = channel::<Job>();
        let (tell, done) = channel();
        let left = Arc::new(AtomicBool::new(false));
        let gone = left.clone();
        let thread = std::thread::Builder::new().name("ipd-encoder".into()).spawn(move || {
            if let Some(mut e) = make() {
                let _ = tell.send(Some(Done { frame: None, config: None, can_recover: false }));
                let mut rate = kbps;
                while let Ok(j) = work.recv() {
                    if j.kbps != rate {
                        rate = j.kbps;
                        e.set_bitrate(rate);
                    }
                    let frame = j.encode(e.as_mut());
                    let _ = tell.send(Some(Done { frame, config: e.config().cloned(), can_recover: e.can_recover() }));
                }
            } else {
                let _ = tell.send(None);
                let _ = work.recv(); // until it is let go: only then is it known whether it was waited for
            }
            if gone.load(Ordering::SeqCst) {
                back();
            }
        });
        let g = Guarded { jobs: Some(jobs), done, left, limit };
        match thread.map(|_| g.wait(to_make)) {
            Ok(Ok(_)) => (g, None),
            Ok(Err(f)) => (g, Some(f)),
            Err(_) => (g, Some(Fault::Failed)),
        }
    }
    fn wait(&self, limit: Duration) -> Result<Done, Fault> {
        match self.done.recv_timeout(limit) {
            Ok(Some(d)) => Ok(d),
            Err(RecvTimeoutError::Timeout) => Err(Fault::Silent),
            _ => Err(Fault::Failed),
        }
    }
    pub fn encode(&self, j: Job) -> Result<Done, Fault> {
        if self.jobs.as_ref().is_none_or(|t| t.send(j).is_err()) {
            return Err(Fault::Failed);
        }
        self.wait(self.limit)
    }
    /// It is silent: no longer waited for. What it still says goes nowhere.
    pub fn leave(self) {
        self.left.store(true, Ordering::SeqCst); // before the drop, which lets the thread go on to its end
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        self.jobs = None;
        if self.left.load(Ordering::SeqCst) {
            return;
        }
        // closed before the next one is made; not for ever
        let t = Instant::now();
        while let Some(rest) = self.limit.checked_sub(t.elapsed()) {
            match self.done.recv_timeout(rest) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        eprintln!("capture: the encoder does not close");
    }
}
