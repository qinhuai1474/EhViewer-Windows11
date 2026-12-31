use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
pub enum Event {
    Bytes(u64, usize),
    Changed,
    Progress(u64, u32, u32),
    Notice(String),
}
#[derive(Clone)]
pub struct Events {
    send: Arc<dyn Fn(Event) + Send + Sync>,
    hidden: Arc<AtomicBool>,
}
impl Events {
    pub fn new(f: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            send: Arc::new(f),
            hidden: Arc::default(),
        }
    }
    pub fn set_hidden(&self, v: bool) {
        self.hidden.store(v, Ordering::Relaxed)
    }
    pub fn hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }
    pub fn changed(&self) {
        if !self.hidden() {
            (self.send)(Event::Changed)
        }
    }
    pub fn bytes(&self, id: u64, n: usize) {
        if !self.hidden() {
            (self.send)(Event::Bytes(id, n))
        }
    }
    pub fn progress(&self, id: u64, current: u32, total: u32) {
        if !self.hidden() {
            (self.send)(Event::Progress(id, current, total))
        }
    }
    pub fn notice(&self, msg: impl Into<String>) {
        (self.send)(Event::Notice(msg.into()))
    }
}
