//! An inbox with a durable effect log and a restartable worker.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Request {
    First,
    Second,
}

pub struct Inbox {
    submitted: BTreeSet<Request>,
    markers: BTreeSet<Request>,
    effects: Vec<Request>,
    running: bool,
    crashed: bool,
    durable_markers: bool,
}

impl Inbox {
    pub fn new(durable_markers: bool) -> Self {
        Self {
            submitted: BTreeSet::new(),
            markers: BTreeSet::new(),
            effects: Vec::new(),
            running: true,
            crashed: false,
            durable_markers,
        }
    }

    pub fn submit(&mut self, request: Request) -> Result<(), &'static str> {
        if self.submitted.insert(request) {
            Ok(())
        } else {
            Err("request already submitted")
        }
    }

    pub fn deliver(&mut self, request: Request) -> Result<(), &'static str> {
        if !self.running || !self.submitted.contains(&request) {
            return Err("delivery requires a running worker and a submission");
        }
        if self.markers.insert(request) {
            self.effects.push(request);
        }
        Ok(())
    }

    pub fn crash(&mut self) -> Result<(), &'static str> {
        if self.crashed {
            return Err("this fixture allows one crash");
        }
        self.crashed = true;
        self.running = false;
        if !self.durable_markers {
            self.markers.clear();
        }
        Ok(())
    }

    pub fn restart(&mut self) -> Result<(), &'static str> {
        if self.running {
            return Err("worker is already running");
        }
        self.running = true;
        Ok(())
    }

    pub fn effect_log(&self) -> &[Request] {
        &self.effects
    }
}
