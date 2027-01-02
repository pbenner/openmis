//! Interpret committed evidence only. A creation intent by itself is ambiguous.
use super::{Binding, Failure, Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Resume {
    Reserved,
    ControlMarked,
    ControlBound,
    ResearchMarked,
    PairBound,
    Sealed,
    ResearchReady,
    Ready,
}
impl Resume {
    pub fn needs_creation(self) -> bool {
        matches!(
            self,
            Self::Reserved | Self::ControlMarked | Self::ControlBound
        )
    }
}
pub(super) fn classify(
    b: &Binding,
    phase: &str,
    control: Store,
    research: Store,
) -> Result<Resume> {
    use Store::*;
    for store in [&control, &research] {
        match store {
            Ready(actual) | Initializing(actual) if actual != b => {
                return Err(Failure("reservation_conflict"));
            }
            Unmarked => return Err(Failure("inspection_required")),
            _ => (),
        }
    }
    match (phase, control, research) {
        ("reserved", Absent, Absent) => Ok(Resume::Reserved),
        ("creating_control", Initializing(_), Absent) => Ok(Resume::ControlMarked),
        ("control_bound", Initializing(_), Absent) => Ok(Resume::ControlBound),
        ("creating_research", Initializing(_), Initializing(_)) => Ok(Resume::ResearchMarked),
        ("pair_bound", Initializing(_), Initializing(_)) => Ok(Resume::PairBound),
        ("sealed", Initializing(_), Initializing(_)) => Ok(Resume::Sealed),
        ("sealed", Initializing(_), Ready(_)) => Ok(Resume::ResearchReady),
        ("sealed", Ready(_), Ready(_)) => Ok(Resume::Ready),
        ("sealed" | "pair_bound", Absent, _)
        | ("sealed" | "pair_bound", _, Absent)
        | ("control_bound" | "creating_research", Absent, _) => Err(Failure("restore_required")),
        _ => Err(Failure("inspection_required")),
    }
}
