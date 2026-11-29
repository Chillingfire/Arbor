use crate::event::Event;
use crate::session::{ApplyError, Phase, Session, is_rewind_target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindPoint {
    pub event_count: usize,
    pub phase: Phase,
    pub head: Option<String>,
    pub reviewed_edits: Option<String>,
}

pub fn rewind_points(events: &[Event]) -> Result<Vec<RewindPoint>, ApplyError> {
    let mut session = Session::new();
    let mut points = Vec::new();
    for (index, event) in events.iter().enumerate() {
        if let Event::Rewound { event_count } = *event {
            session = session.rewound(&events[..index], event_count)?;
            continue;
        }
        let phase_before = session.phase().clone();
        session.apply(event)?;
        let phase = session.phase();
        if *phase == phase_before || !is_rewind_target(phase) {
            continue;
        }
        let event_count = index + 1;
        let reviewed_edits = match phase {
            Phase::ScaffoldCheckpoint { .. } | Phase::RevisionCheckpoint { .. } => {
                match committed_edits(&events[event_count..]) {
                    Some(edits) => edits,
                    None => continue,
                }
            }
            _ => None,
        };
        points.push(RewindPoint {
            event_count,
            phase: phase.clone(),
            head: session.commits().last().map(|commit| commit.hash.clone()),
            reviewed_edits,
        });
    }
    Ok(points)
}

fn committed_edits(later_events: &[Event]) -> Option<Option<String>> {
    let mut decisive = later_events.iter().filter(|event| {
        !matches!(
            event,
            Event::UsageRecorded { .. }
                | Event::BudgetCapSet { .. }
                | Event::RevisionCheckpointsSet { .. }
                | Event::ClarificationModeSet { .. }
                | Event::RunEnded { .. }
        )
    });
    match (decisive.next()?, decisive.next()?) {
        (Event::ScaffoldApproved, Event::SkeletonCommitted { commit })
        | (Event::RevisionApproved, Event::RevisionCommitted { commit }) => Some(commit.clone()),
        _ => None,
    }
}
