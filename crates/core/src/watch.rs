//! Waits at the server, so that new messages show up at once (IMAP IDLE).
//! One quiet connection for the inbox of each account.

use crate::engine::{lock, Cmd, Shared, Slot};
use crate::imap::Imap;
use crate::store::{Account, Role};
use crate::Res;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender as Tx;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Watch {
    now: HashMap<String, (Account, Arc<AtomicBool>)>,
}

impl Watch {
    /// Starts and stops connections so that they fit the accounts.
    pub fn set(&mut self, all: &[Account], on: bool, s: &Arc<Mutex<Shared>>, slot: &Slot, tx: &Tx<Cmd>) {
        self.now.retain(|id, (a, stop)| {
            let keep = on && all.iter().any(|x| x.id == *id && (&x.host, x.port, x.login()) == (&a.host, a.port, a.login()));
            if !keep {
                stop.store(true, Ordering::Relaxed);
            }
            keep
        });
        for a in all.iter().filter(|_| on) {
            if self.now.contains_key(&a.id) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            self.now.insert(a.id.clone(), (a.clone(), stop.clone()));
            let (a, s, slot, tx) = (a.clone(), s.clone(), slot.clone(), tx.clone());
            std::thread::spawn(move || run(&a, &s, &slot, &tx, &stop));
        }
    }
}

fn run(a: &Account, s: &Arc<Mutex<Shared>>, slot: &Slot, tx: &Tx<Cmd>, stop: &AtomicBool) {
    let off = || stop.load(Ordering::Relaxed);
    let mut pause = 20u64;
    while !off() {
        let begun = std::time::Instant::now();
        match hold(a, s, slot, tx, stop) {
            // The server cannot do this. The regular look is enough then.
            Ok(false) => return,
            Ok(true) | Err(_) => {}
        }
        // A connection that lasted was fine, others wait longer and longer.
        pause = if begun.elapsed() > Duration::from_secs(300) { 5 } else { (pause * 2).min(900) };
        for _ in 0..pause {
            if off() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

fn hold(a: &Account, s: &Arc<Mutex<Shared>>, slot: &Slot, tx: &Tx<Cmd>, stop: &AtomicBool) -> Res<bool> {
    let inbox = lock(s).folders.get(&a.id).and_then(|l| l.iter().find(|f| f.role == Role::Inbox)).map(|f| (f.raw.clone(), f.dir.clone()));
    let Some((raw, dir)) = inbox else { return Err("inbox".into()) };
    let store = lock(slot).clone().ok_or("store")?;
    let pass = store.password(&a.id)?;
    let mut c = Imap::connect(&a.host, a.port)?;
    c.login(a.login(), &pass)?;
    drop(pass);
    if !c.can_wait() {
        c.logout();
        return Ok(false);
    }
    c.examine(&raw)?;
    while !stop.load(Ordering::Relaxed) {
        if c.wait(Duration::from_secs(540), || stop.load(Ordering::Relaxed))? {
            let _ = tx.send(Cmd::News(a.id.clone(), dir.clone()));
        }
    }
    c.logout();
    Ok(true)
}
