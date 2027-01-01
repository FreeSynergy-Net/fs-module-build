//! Rows of the machine guard on fake readings of the machine.
//!
//! Pattern: none (tests).

use std::path::{Path, PathBuf};

use crate::guard::{DiskStep, Limit, Machine, Reading, Unreadable, verdict};

struct Fake {
    ram: Option<u64>,
    load: Option<f64>,
    disk: Option<u64>,
    running: Option<bool>,
}

impl Fake {
    /// A roomy machine: lots of RAM, no load, a big disk, no model server.
    fn roomy() -> Self {
        Self {
            ram: Some(200),
            load: Some(1.0),
            disk: Some(500),
            running: Some(false),
        }
    }
}

impl Reading for Fake {
    fn available_ram_gb(&self) -> Option<u64> {
        self.ram
    }
    fn load15(&self) -> Option<f64> {
        self.load
    }
    fn free_disk_gb(&self, _path: &Path) -> Option<u64> {
        self.disk
    }
    fn process_running(&self, _name: &str) -> Option<bool> {
        self.running
    }
}

fn machine() -> Machine {
    Machine {
        enabled: true,
        pipes_floor: 2,
        ram_floor_gb: 60,
        load15_ceiling: 20.0,
        disk_path: PathBuf::from("/srv"),
        disk_steps: vec![
            DiskStep {
                free_gb_over: 149,
                pipes: 3,
            },
            DiskStep {
                free_gb_over: 300,
                pipes: 4,
            },
        ],
        hold_while_running: vec!["llama-server".into()],
    }
}

#[test]
fn a_roomy_machine_gets_every_pipe_and_no_limit() {
    let v = verdict(&machine(), 4, &Fake::roomy());
    assert_eq!((v.pipes, v.limit), (4, None));
}

#[test]
fn a_running_model_server_holds_the_queue_at_the_floor_and_is_named() {
    let v = verdict(
        &machine(),
        4,
        &Fake {
            running: Some(true),
            ..Fake::roomy()
        },
    );
    assert_eq!(v.pipes, 2);
    assert_eq!(v.limit, Some(Limit::Process("llama-server".into())));
}

#[test]
fn too_little_ram_holds_the_queue_and_the_floor_itself_is_not_enough() {
    for ram in [60, 10, 0] {
        let v = verdict(
            &machine(),
            4,
            &Fake {
                ram: Some(ram),
                ..Fake::roomy()
            },
        );
        assert_eq!(v.pipes, 2, "ram {ram}");
        assert_eq!(v.limit.map(|l| l.word()), Some("limit-ram"));
    }
}

#[test]
fn a_high_load_holds_the_queue_at_the_ceiling_too() {
    for load in [20.0, 196.0] {
        let v = verdict(
            &machine(),
            4,
            &Fake {
                load: Some(load),
                ..Fake::roomy()
            },
        );
        assert_eq!(
            (v.pipes, v.limit.map(|l| l.word())),
            (2, Some("limit-load")),
            "load {load}"
        );
    }
}

#[test]
fn the_disk_steps_give_four_three_or_the_floor() {
    for (free, pipes) in [(301, 4), (300, 3), (200, 3), (150, 3), (149, 2), (10, 2)] {
        let v = verdict(
            &machine(),
            4,
            &Fake {
                disk: Some(free),
                ..Fake::roomy()
            },
        );
        assert_eq!(v.pipes, pipes, "free {free}");
        assert_eq!(v.limit.is_some(), pipes < 4, "free {free}");
    }
}

#[test]
fn the_guard_never_raises_above_the_most_the_settings_allow() {
    let v = verdict(&machine(), 2, &Fake::roomy());
    assert_eq!((v.pipes, v.limit), (2, None));
    let v = verdict(
        &machine(),
        1,
        &Fake {
            ram: Some(1),
            ..Fake::roomy()
        },
    );
    assert_eq!(v.pipes, 1);
}

#[test]
fn a_reading_that_cannot_be_taken_counts_as_the_worst_case() {
    let v = verdict(&machine(), 4, &Unreadable);
    assert_eq!(v.pipes, 2);
    assert!(matches!(v.limit, Some(Limit::Process(_))));
    for fake in [
        Fake {
            ram: None,
            ..Fake::roomy()
        },
        Fake {
            load: None,
            ..Fake::roomy()
        },
        Fake {
            disk: None,
            ..Fake::roomy()
        },
    ] {
        assert_eq!(verdict(&machine(), 4, &fake).pipes, 2);
    }
}

#[test]
fn every_limit_names_itself_with_the_values_that_decided() {
    let text = Limit::Ram {
        have: Some(12),
        floor: 60,
    }
    .to_string();
    assert_eq!(text, "limit-ram: available RAM 12 GB, floor 60 GB");
    assert!(
        Limit::Load {
            have: None,
            ceiling: 20.0
        }
        .to_string()
        .contains("unreadable")
    );
}

#[test]
fn a_guard_that_is_off_judges_nothing() {
    let off = Machine {
        enabled: false,
        ..machine()
    };
    let v = verdict(
        &off,
        4,
        &Fake {
            ram: Some(1),
            load: Some(900.0),
            disk: Some(1),
            running: Some(true),
        },
    );
    assert_eq!((v.pipes, v.limit), (4, None));
}

#[test]
fn a_switched_off_guard_may_carry_any_profile_and_a_switched_on_one_may_not() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.toml");
    let broken = "[machine]\nenabled = false\npipes_floor = 0\nram_floor_gb = 0\nload15_ceiling = 0.0\ndisk_path = \"/srv\"\ndisk_steps = []\nhold_while_running = []\n";
    std::fs::write(&file, broken).unwrap();
    assert!(crate::Settings::load(Some(&file)).is_ok());
    std::fs::write(&file, broken.replace("enabled = false", "enabled = true")).unwrap();
    assert!(crate::Settings::load(Some(&file)).is_err());
}

#[test]
fn the_shipped_profile_is_off_with_three_pipes() {
    let s = crate::Settings::builtin().unwrap();
    assert!(!s.machine.enabled);
    assert_eq!(s.pipes, 3);
}

#[test]
fn a_profile_that_cannot_work_is_refused() {
    assert!(machine().check().is_ok());
    for broken in [
        Machine {
            disk_steps: vec![],
            ..machine()
        },
        Machine {
            pipes_floor: 0,
            ..machine()
        },
        Machine {
            ram_floor_gb: 0,
            ..machine()
        },
        Machine {
            load15_ceiling: 0.0,
            ..machine()
        },
    ] {
        assert!(broken.check().is_err());
    }
}
