use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Pause,
    Resume,
    Tick(u64),
    Grant,
    Publish,
    Deliver,
    Stage,
    Persist,
    Ack,
    AtomicFence,
    Restart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    ClockAdvanced,
    Expired,
    FenceAcknowledged(u64),
    WriteAccepted(u64),
    WriteRejected(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Policy {
    Early,
    Durable,
    AtomicWrite,
}

impl Policy {
    pub fn scenario(self) -> &'static str {
        match self {
            Self::Early => "Early",
            Self::Durable => "Durable",
            Self::AtomicWrite => "AtomicWrite",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lease {
    Old,
    Expired,
    New,
}

// The virtual disk survives device replacement. This is a simulation of
// the persistence boundary and makes no claim about a filesystem.
#[derive(Default)]
struct Disk {
    floor: u64,
    applied: u64,
}

#[derive(Default)]
struct Device {
    staged: bool,
}

pub struct Simulation {
    policy: Policy,
    deadline: u64,
    now: u64,
    granted: bool,
    pub paused: bool,
    pub pending: bool,
    pub restarted: bool,
    pub acknowledged: u64,
    disk: Disk,
    device: Device,
}

impl Simulation {
    pub fn new(policy: Policy, deadline: u64) -> Self {
        Self {
            policy,
            deadline,
            now: 0,
            granted: false,
            paused: false,
            pending: false,
            restarted: false,
            acknowledged: 0,
            disk: Disk::default(),
            device: Device::default(),
        }
    }

    pub fn lease(&self) -> Lease {
        if self.granted {
            Lease::New
        } else if self.now >= self.deadline {
            Lease::Expired
        } else {
            Lease::Old
        }
    }

    pub fn stored(&self) -> u64 {
        self.disk.floor
    }

    pub fn applied(&self) -> u64 {
        self.disk.applied
    }

    pub fn staged(&self) -> bool {
        self.device.staged
    }

    pub fn execute(&mut self, command: Command) -> Option<Reply> {
        const OLD: u64 = 1;
        const NEW: u64 = 2;
        match command {
            Command::Tick(next) if next >= self.now => {
                let expires = self.now < self.deadline && next >= self.deadline;
                self.now = next;
                return Some(if expires {
                    Reply::Expired
                } else {
                    Reply::ClockAdvanced
                });
            }
            Command::Grant if self.lease() == Lease::Expired => self.granted = true,
            Command::Pause if !self.paused => self.paused = true,
            Command::Resume if self.paused => self.paused = false,
            Command::Publish if !self.paused && !self.pending => self.pending = true,
            Command::Deliver if self.pending => {
                self.pending = false;
                if self.device.staged || self.disk.floor > OLD {
                    return Some(Reply::WriteRejected(OLD));
                }
                self.disk.floor = OLD;
                self.disk.applied = OLD;
                return Some(Reply::WriteAccepted(OLD));
            }
            Command::Stage
                if self.policy != Policy::AtomicWrite
                    && self.granted
                    && !self.device.staged
                    && self.disk.floor != NEW =>
            {
                self.device.staged = true;
            }
            Command::Persist if self.device.staged => {
                self.disk.floor = NEW;
                self.device.staged = false;
            }
            Command::Ack
                if self.policy != Policy::AtomicWrite
                    && self.granted
                    && self.acknowledged != NEW
                    && (self.disk.floor == NEW
                        || (self.policy == Policy::Early && self.device.staged)) =>
            {
                self.acknowledged = NEW;
                return Some(Reply::FenceAcknowledged(NEW));
            }
            Command::AtomicFence if self.policy == Policy::AtomicWrite && self.granted => {
                self.disk.floor = NEW;
                self.acknowledged = NEW;
                return Some(Reply::FenceAcknowledged(NEW));
            }
            Command::Restart if !self.restarted => {
                self.device = Device::default();
                self.restarted = true;
            }
            _ => return None,
        }
        Some(Reply::Done)
    }
}
