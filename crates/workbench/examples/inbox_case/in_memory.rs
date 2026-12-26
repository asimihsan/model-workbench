use model_workbench::Witness;

use super::{DEFAULT_WORK_LIMIT, State, Value, atom, field, produce};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Observation {
    phase: &'static str,
    effect: bool,
    applications: u8,
}

struct Receiver {
    observed: Observation,
    marker: bool,
    preserve_marker: bool,
}

impl Receiver {
    fn new(preserve_marker: bool) -> Self {
        Self {
            observed: Observation {
                phase: "Running",
                effect: false,
                applications: 0,
            },
            marker: false,
            preserve_marker,
        }
    }

    fn deliver(&mut self) {
        assert_ne!(self.observed.phase, "Down");
        if !self.marker {
            self.observed.effect = true;
            self.observed.applications += 1;
            self.marker = true;
        }
    }

    fn crash(&mut self) {
        assert_eq!(self.observed.phase, "Running");
        self.observed.phase = "Down";
        self.marker &= self.preserve_marker;
    }

    fn recover(&mut self) {
        assert_eq!(self.observed.phase, "Down");
        self.observed.phase = "Restarted";
    }
}

fn expected(state: &State) -> Observation {
    let phase = ["Running", "Down", "Restarted"]
        .into_iter()
        .find(|phase| field(state, "phase") == Some(&atom("Phase", phase)))
        .expect("known model phase");
    let first = atom("Request", "First");
    let Some(Value::Set(effects)) = field(state, "effects") else {
        panic!("expected an effect set");
    };
    let Some(Value::Map(counts)) = field(state, "applications") else {
        panic!("expected an application count map");
    };
    let count = &counts
        .iter()
        .find(|(request, _)| request == &first)
        .unwrap()
        .1;
    let applications = ["Never", "Once", "Repeated"]
        .into_iter()
        .position(|name| atom("Count", name) == *count)
        .expect("known application count");
    Observation {
        phase,
        effect: effects.contains(&first),
        applications: u8::try_from(applications).unwrap(),
    }
}

fn drive(witness: &Witness, preserve_marker: bool) -> Option<(usize, Observation, Observation)> {
    let mut receiver = Receiver::new(preserve_marker);
    assert_eq!(receiver.observed, expected(&witness.initial));
    let mut submitted = false;
    for (index, step) in witness.steps.iter().enumerate() {
        match step.action.as_str() {
            "submit" => {
                assert!(!submitted);
                submitted = true;
            }
            "commit" | "duplicate" => {
                assert!(submitted);
                receiver.deliver();
            }
            "crash" => receiver.crash(),
            "recover" => receiver.recover(),
            action => panic!("unexpected action {action} in verified case"),
        }
        let expected = expected(&step.destination);
        if receiver.observed != expected {
            return Some((index + 1, expected, receiver.observed));
        }
    }
    None
}

#[test]
fn one_verified_schedule_distinguishes_two_marker_lifetimes() {
    let report = produce(DEFAULT_WORK_LIMIT).unwrap();
    let witness: Witness = serde_json::from_value(report["witness"].clone()).unwrap();
    assert_eq!(drive(&witness, true), None);
    assert_eq!(
        drive(&witness, false),
        Some((
            5,
            Observation {
                phase: "Restarted",
                effect: true,
                applications: 1
            },
            Observation {
                phase: "Restarted",
                effect: true,
                applications: 2
            },
        ))
    );
}
