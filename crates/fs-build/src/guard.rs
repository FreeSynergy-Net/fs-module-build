//! The machine guard: how many pipes the machine may use right now.
//!
//! Pattern: Strategy (the readings of the machine are a trait: the real one reads `/proc`, a test hands in a fake) + Specification (each
//! limit is one named, data-driven rule). The guard only LOWERS the number of pipes, never raises it above `build.pipes`. It is the port of
//! the guard of `build-slot.sh` (load jam of 27.12.2026): every limit is a value of the profile `[machine]` in the settings, no constant here.
//! A reading that cannot be taken counts as the worst case (fail closed, as the script did).

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// One step of the disk rule: more than `free_gb_over` free gigabytes allows `pipes` pipes.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct DiskStep {
    /// Free space (gigabytes) the volume must be above.
    pub free_gb_over: u64,
    /// Pipes this step allows.
    pub pipes: usize,
}

/// The limits of the machine, from the settings (`[machine]`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Machine {
    /// Whether the guard judges at all. OFF is the default of the user (28.12.2026: four fixed slots, no guard; `build-slot.sh`: `BUILD_SLOTS_AUTO=1` turns it on);
    /// with it off, `verdict` returns the most pipes the settings allow and no limit.
    pub enabled: bool,
    /// Pipes while any limit holds the queue back (and the least the guard ever returns).
    pub pipes_floor: usize,
    /// Available RAM (gigabytes) must be ABOVE this.
    pub ram_floor_gb: u64,
    /// The 15-minute load average must be BELOW this.
    pub load15_ceiling: f64,
    /// The volume whose free space is read.
    pub disk_path: PathBuf,
    /// The disk rule: the first step (from the highest) whose `free_gb_over` is exceeded gives the pipes; below all steps the floor holds.
    pub disk_steps: Vec<DiskStep>,
    /// A process of this name running (a model server using the RAM) holds the queue at the floor.
    pub hold_while_running: Vec<String>,
}

impl Machine {
    /// The profile is usable: floors above zero, a disk step, hold names a process name can carry. It does NOT compare the values with the shipped
    /// ones: a person may set the limits as the machine needs them (the guard may be switched off, `enabled`).
    ///
    /// # Errors
    /// The name of the word that tells what is wrong.
    pub fn check(&self) -> Result<(), &'static str> {
        let sane = self.pipes_floor >= 1
            && self.ram_floor_gb >= 1
            && self.load15_ceiling > 0.0
            && !self.disk_steps.is_empty()
            && self.disk_steps.iter().all(|s| s.pipes >= 1)
            // the kernel keeps 15 bytes of a process name in `/proc/<pid>/comm`: a longer name could never match
            && self.hold_while_running.iter().all(|n| !n.is_empty() && n.len() <= 15);
        if sane { Ok(()) } else { Err("refused-machine") }
    }
}

/// A machine that cannot be read at all (a system without a reading of its own): every reading is `None`, so the guard holds the queue at the floor.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unreadable;

impl Reading for Unreadable {
    fn available_ram_gb(&self) -> Option<u64> {
        None
    }
    fn load15(&self) -> Option<f64> {
        None
    }
    fn free_disk_gb(&self, _path: &Path) -> Option<u64> {
        None
    }
    fn process_running(&self, _name: &str) -> Option<bool> {
        None
    }
}

/// What the machine looks like right now. `None` = could not be read.
pub trait Reading {
    /// Available RAM in gigabytes.
    fn available_ram_gb(&self) -> Option<u64>;
    /// The 15-minute load average.
    fn load15(&self) -> Option<f64>;
    /// Free space of the volume of `path`, in gigabytes.
    fn free_disk_gb(&self, path: &Path) -> Option<u64>;
    /// Whether a process with this name runs; `None` = could not be looked at.
    fn process_running(&self, name: &str) -> Option<bool>;
}

/// The limit that held the queue back, with the values that decided it.
#[derive(Clone, Debug, PartialEq)]
pub enum Limit {
    /// A listed process runs.
    Process(String),
    /// Available RAM is not above the floor (`have` = `None` when unreadable).
    Ram {
        /// What was read.
        have: Option<u64>,
        /// The floor of the profile.
        floor: u64,
    },
    /// The load average is not below the ceiling (`have` = `None` when unreadable).
    Load {
        /// What was read.
        have: Option<f64>,
        /// The ceiling of the profile.
        ceiling: f64,
    },
    /// Free disk is not above the step that allows all pipes (`have` = `None` when unreadable).
    Disk {
        /// What was read.
        have: Option<u64>,
        /// The step (free gigabytes) that was not exceeded, or the lowest step when none was.
        step_over: u64,
    },
}

impl Limit {
    /// The name of the limit (a word of the queue, the same in every language).
    #[must_use]
    pub fn word(&self) -> &'static str {
        match self {
            Self::Process(_) => "limit-process",
            Self::Ram { .. } => "limit-ram",
            Self::Load { .. } => "limit-load",
            Self::Disk { .. } => "limit-disk",
        }
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn seen<T: fmt::Display>(v: Option<&T>) -> String {
            v.map_or_else(|| "unreadable".into(), ToString::to_string)
        }
        write!(f, "{}: ", self.word())?;
        match self {
            Self::Process(n) => write!(f, "{n} is running"),
            Self::Ram { have, floor } => {
                write!(
                    f,
                    "available RAM {} GB, floor {floor} GB",
                    seen(have.as_ref())
                )
            }
            Self::Load { have, ceiling } => {
                write!(f, "load-15 {}, ceiling {ceiling}", seen(have.as_ref()))
            }
            Self::Disk { have, step_over } => {
                write!(
                    f,
                    "free disk {} GB, step over {step_over} GB",
                    seen(have.as_ref())
                )
            }
        }
    }
}

/// How many pipes now, and the limit that lowered it (none when the machine is unrestricted).
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// Pipes the queue may use for NEW starts.
    pub pipes: usize,
    /// What lowered it below `max_pipes`.
    pub limit: Option<Limit>,
}

/// The guard of `build-slot.sh` (`auto_slots`): the order of the rules is the script's (process, RAM, load, disk).
#[must_use]
pub fn verdict(machine: &Machine, max_pipes: usize, reading: &dyn Reading) -> Verdict {
    if !machine.enabled {
        return Verdict {
            pipes: max_pipes,
            limit: None,
        };
    }
    let floor = machine.pipes_floor.min(max_pipes).max(1);
    let held = |limit: Limit| Verdict {
        pipes: floor,
        limit: Some(limit),
    };
    for name in &machine.hold_while_running {
        if reading.process_running(name) != Some(false) {
            return held(Limit::Process(name.clone()));
        }
    }
    let ram = reading.available_ram_gb();
    if ram.is_none_or(|have| have <= machine.ram_floor_gb) {
        return held(Limit::Ram {
            have: ram,
            floor: machine.ram_floor_gb,
        });
    }
    let load = reading.load15();
    if load.is_none_or(|have| have >= machine.load15_ceiling) {
        return held(Limit::Load {
            have: load,
            ceiling: machine.load15_ceiling,
        });
    }
    let free = reading.free_disk_gb(&machine.disk_path);
    let mut steps = machine.disk_steps.clone();
    steps.sort_by_key(|s| std::cmp::Reverse(s.free_gb_over));
    let allowed = free.and_then(|have| steps.iter().find(|s| have > s.free_gb_over));
    let Some(step) = allowed else {
        let lowest = steps.last().map_or(0, |s| s.free_gb_over);
        return held(Limit::Disk {
            have: free,
            step_over: lowest,
        });
    };
    if step.pipes < max_pipes {
        return Verdict {
            pipes: step.pipes.max(floor),
            limit: Some(Limit::Disk {
                have: free,
                step_over: step.free_gb_over,
            }),
        };
    }
    Verdict {
        pipes: max_pipes,
        limit: None,
    }
}
