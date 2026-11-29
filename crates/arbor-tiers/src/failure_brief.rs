use arbor_core::{RevisionRound, WorkUnitFailure};
use arbor_prompts::estimate_tokens;

const TRIMMED: &str = "\n[… trimmed to fit the Failure Brief]";

pub fn failure_brief(
    failure: &WorkUnitFailure,
    revisions: &[RevisionRound],
    allowance_tokens: u32,
) -> String {
    let mut sections = vec![format!(
        "# Failure Brief\n\nEarlier Writers failed {} even after the Scaffolder revised it. Use \
         this to avoid their mistakes; the output contract and the rules above still apply.",
        failure.id
    )];
    if let Some(broken) = &failure.broken_region {
        sections.push(format!("## Broken Region\n\n{}", broken.problem));
    }
    if let Some(missing_items) = &failure.missing_response {
        sections.push(format!(
            "## What a Writer said its Context Pack lacked\n\n{}",
            bullets(missing_items)
        ));
    }
    let diagnoses: Vec<String> = revisions
        .iter()
        .filter(|round| revised_unit(round, failure))
        .map(|round| round.revision.diagnosis.clone())
        .collect();
    if !diagnoses.is_empty() {
        sections.push(format!(
            "## The Scaffolder's diagnoses, oldest first\n\n{}",
            bullets(&diagnoses)
        ));
    }
    let Some(latest) = failure.attempts.last() else {
        return within_allowance(sections.join("\n\n"), allowance_tokens);
    };
    let error_section = |error: &str| format!("## The latest error\n\n```\n{error}\n```");
    let without_error = sections.join("\n\n");
    let overhead = without_error.len() + "\n\n".len() + error_section("").len();
    let room = allowance_chars(allowance_tokens).saturating_sub(overhead);
    sections.push(error_section(&trimmed(latest.error.trim(), room)));
    within_allowance(sections.join("\n\n"), allowance_tokens)
}

pub fn hint_input(hint: &str) -> String {
    format!(
        "# The Human Operator's hint\n\nThe Human Operator looked at the failure and sent this \
         hint. Follow it.\n\n{hint}"
    )
}

fn revised_unit(round: &RevisionRound, failure: &WorkUnitFailure) -> bool {
    round.cause.work_unit() == Some(failure.id)
        || round
            .revision
            .work_units
            .iter()
            .any(|unit| unit.id == failure.id)
}

fn bullets(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| format!("- {}", line.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn allowance_chars(allowance_tokens: u32) -> usize {
    usize::try_from(allowance_tokens).unwrap_or(usize::MAX) * 5 / 2
}

fn within_allowance(brief: String, allowance_tokens: u32) -> String {
    if estimate_tokens(&brief) <= allowance_tokens {
        return brief;
    }
    trimmed(&brief, allowance_chars(allowance_tokens))
}

fn trimmed(text: &str, room: usize) -> String {
    if text.len() <= room {
        return text.to_owned();
    }
    let mut end = room.saturating_sub(TRIMMED.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{TRIMMED}", &text[..end])
}
