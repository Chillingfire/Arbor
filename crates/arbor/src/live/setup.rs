use std::io;
use std::ops::ControlFlow;
use std::sync::mpsc::{self, TryRecvError};
use std::thread;

use arbor_config::{
    ProbeCache, RoleConfig, Roles, probe_cache_path, roles_set_by_project, save_api_key,
    save_changed_roles,
};
use arbor_llm::{LlmClient, OpenRouterClient, ProbeReport, probe_model};
use arbor_tui::{App, KeyStorage, SetupDialog, SetupOutcome, Tone, draw_setup};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, Event as TerminalEvent, KeyCode, KeyEventKind, KeyModifiers,
};

use super::{FRAME, Project};

pub(super) fn settle(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    project: &mut Project,
) -> io::Result<ControlFlow<()>> {
    if settle_api_key(terminal, app, project)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    settle_models(terminal, app, project)
}

fn settle_api_key(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    project: &mut Project,
) -> io::Result<ControlFlow<()>> {
    if !matches!(project.api_key(), Ok(None)) {
        return Ok(ControlFlow::Continue(()));
    }
    let mut dialog = SetupDialog::api_key(None);
    loop {
        let (api_key, storage) = match next_outcome(terminal, app, &mut dialog)? {
            SetupOutcome::ApiKey { api_key, storage } => (api_key, storage),
            SetupOutcome::UncheckedApiKey(api_key) => {
                app.view.push_note(
                    "The API key is used unchecked and kept for this session only, so it is asked \
                     for and checked again next run.",
                    Tone::Failure,
                );
                project.typed_api_key = Some(api_key);
                return Ok(ControlFlow::Continue(()));
            }
            _ => return Ok(ControlFlow::Break(())),
        };
        dialog.set_checking(true);
        let key_to_check = api_key.clone();
        let checked = wait_for(terminal, app, &dialog, move || {
            block_on(async move { OpenRouterClient::new(key_to_check).check_key().await })
        })?;
        match checked {
            None => return Ok(ControlFlow::Break(())),
            Some(Err(runtime_problem)) => dialog = SetupDialog::api_key(Some(runtime_problem)),
            Some(Ok(Err(key_error))) if key_error.is_temporary() => {
                dialog = SetupDialog::unchecked_api_key(key_error.to_string(), api_key, storage);
            }
            Some(Ok(Err(key_error))) => dialog = SetupDialog::api_key(Some(key_error.to_string())),
            Some(Ok(Ok(()))) => {
                if storage == KeyStorage::UserConfig {
                    save_key(app, project, &api_key);
                }
                project.typed_api_key = Some(api_key);
                return Ok(ControlFlow::Continue(()));
            }
        }
    }
}

fn save_key(app: &mut App, project: &Project, api_key: &str) {
    let Some(user_config) = &project.user_config else {
        app.view.push_note(
            "There is no user config folder, so the key is kept for this session only.",
            Tone::Failure,
        );
        return;
    };
    match save_api_key(user_config, api_key) {
        Ok(()) => app.view.push_note(
            format!("Saved the API key to {}.", user_config.display()),
            Tone::Operator,
        ),
        Err(err) => app.view.push_note(
            format!("Could not save the API key, so it is kept for this session only: {err}"),
            Tone::Failure,
        ),
    }
}

fn settle_models(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    project: &mut Project,
) -> io::Result<ControlFlow<()>> {
    let cache_path = project.user_config.as_deref().map(probe_cache_path);
    let mut cache = cache_path
        .as_deref()
        .map(ProbeCache::load)
        .unwrap_or_default();
    let config_problems = range_problems(&project.config.roles);
    if config_problems.is_empty() && cache.unprobed(&project.config.roles).is_empty() {
        return Ok(ControlFlow::Continue(()));
    }
    let Ok(Some(api_key)) = project.api_key() else {
        return Ok(ControlFlow::Continue(()));
    };
    let mut dialog = SetupDialog::models(project.config.roles.clone(), config_problems);
    loop {
        let roles = match next_outcome(terminal, app, &mut dialog)? {
            SetupOutcome::Roles(roles) => roles,
            SetupOutcome::UnprobedRoles(roles) => {
                app.view
                    .push_note(unprobed_note(&cache.unprobed(&roles)), Tone::Failure);
                use_roles(app, project, roles);
                return Ok(ControlFlow::Continue(()));
            }
            _ => return Ok(ControlFlow::Break(())),
        };
        let chosen_problems = range_problems(&roles);
        if !chosen_problems.is_empty() {
            dialog = SetupDialog::models(roles, chosen_problems);
            continue;
        }
        dialog.set_checking(true);
        let unprobed = cache.unprobed(&roles);
        let key_for_probes = api_key.clone();
        let probed = wait_for(terminal, app, &dialog, move || {
            let client = OpenRouterClient::new(key_for_probes);
            block_on(async move { probe_all(&client, unprobed).await })
        })?;
        let probe_round = match probed {
            None => return Ok(ControlFlow::Break(())),
            Some(Err(runtime_problem)) => ProbeRound {
                refusals: vec![runtime_problem],
                ..ProbeRound::default()
            },
            Some(Ok(probe_round)) => probe_round,
        };
        for (role, _) in &probe_round.passed {
            cache.record(role);
        }
        if let Some(cache_path) = &cache_path
            && let Err(err) = cache.save(cache_path)
        {
            app.view.push_note(
                format!(
                    "Could not save the probe cache, so the models are probed again next run: {err}"
                ),
                Tone::Failure,
            );
        }
        if !probe_round.refusals.is_empty() {
            let mut problems = probe_round.refusals;
            problems.extend(probe_round.unreachable);
            dialog = SetupDialog::models(roles, problems);
            continue;
        }
        if !probe_round.unreachable.is_empty() {
            dialog = SetupDialog::unprobed_models(roles, probe_round.unreachable);
            continue;
        }
        for note in probe_notes(&roles, &probe_round.passed) {
            app.view.push_note(note, Tone::Progress);
        }
        use_roles(app, project, roles);
        return Ok(ControlFlow::Continue(()));
    }
}

fn use_roles(app: &mut App, project: &mut Project, roles: Roles) {
    let pinned = pinned_by_project(
        &roles,
        &project.config.roles,
        &roles_set_by_project(&project.root),
    );
    if !pinned.is_empty() {
        app.view.push_note(
            format!(
                "arbor.toml sets the {} role, which wins over the user config, so this choice holds for this run only. Change it in arbor.toml to keep it.",
                pinned.join(" and ")
            ),
            Tone::Failure,
        );
    }
    if roles != project.config.roles
        && let Some(user_config) = &project.user_config
        && let Err(err) = save_changed_roles(user_config, &roles, &project.config.roles)
    {
        app.view.push_note(
            format!("Could not save the models to the user config, so they hold for this run only: {err}"),
            Tone::Failure,
        );
    }
    app.status.models = roles.named().map(|(_, role)| role.model.clone());
    project.config.roles = roles;
}

fn pinned_by_project(
    chosen: &Roles,
    configured: &Roles,
    project_role_names: &[String],
) -> Vec<&'static str> {
    chosen
        .named()
        .into_iter()
        .zip(configured.named())
        .filter(|((_, chosen_role), (_, configured_role))| chosen_role != configured_role)
        .map(|((role_name, _), _)| role_name)
        .filter(|role_name| {
            project_role_names
                .iter()
                .any(|project_role| project_role.eq_ignore_ascii_case(role_name))
        })
        .collect()
}

fn range_problems(roles: &Roles) -> Vec<String> {
    roles
        .temperature_problems()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[derive(Debug, Default, PartialEq)]
struct ProbeRound {
    passed: Vec<(RoleConfig, ProbeReport)>,
    refusals: Vec<String>,
    unreachable: Vec<String>,
}

async fn probe_all(client: &dyn LlmClient, unprobed: Vec<RoleConfig>) -> ProbeRound {
    let mut probe_round = ProbeRound::default();
    for role in unprobed {
        match probe_model(client, &role.model, role.temperature).await {
            Ok(report) => probe_round.passed.push((role, report)),
            Err(failure) if failure.is_temporary() => {
                probe_round.unreachable.push(failure.to_string());
            }
            Err(failure) => probe_round.refusals.push(failure.to_string()),
        }
    }
    probe_round
}

fn unprobed_note(unprobed: &[RoleConfig]) -> String {
    let models: Vec<String> = unprobed
        .iter()
        .map(|role| format!("{} at {}", role.model, role.temperature))
        .collect();
    format!(
        "Continuing without probing {}, so they are probed again next run.",
        models.join(", ")
    )
}

fn probe_notes(roles: &Roles, passed: &[(RoleConfig, ProbeReport)]) -> Vec<String> {
    let mut notes = Vec::new();
    let recommended = Roles::recommended();
    for ((role_name, role), (_, recommended_role)) in
        roles.named().into_iter().zip(recommended.named())
    {
        if role == recommended_role {
            continue;
        }
        let Some((_, report)) = passed.iter().find(|(probed, _)| probed == role) else {
            continue;
        };
        if !report.supports_temperature {
            notes.push(format!(
                "The {role_name} model {} doesn't list temperature as supported, so providers may \
                 ignore its temperature {}.",
                role.model, role.temperature
            ));
        }
        if role_name == "Writer" && !report.supports_seed {
            notes.push(format!(
                "The Writer model {} doesn't list seed as supported, so Writer replies are not \
                 reproducible.",
                role.model
            ));
        }
    }
    let cost_usd: f64 = passed.iter().map(|(_, report)| report.cost_usd).sum();
    notes.push(format!(
        "Probed {} model{} for ${cost_usd:.4}. A provider may still clamp a temperature silently.",
        passed.len(),
        if passed.len() == 1 { "" } else { "s" }
    ));
    notes
}

fn block_on<T>(future: impl Future<Output = T>) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| format!("Could not start the async runtime: {err}"))?;
    Ok(runtime.block_on(future))
}

fn draw(terminal: &mut DefaultTerminal, app: &App, dialog: &SetupDialog) -> io::Result<()> {
    terminal.draw(|frame| {
        app.draw(frame);
        draw_setup(frame, dialog);
    })?;
    Ok(())
}

fn is_ctrl_c(terminal_event: &TerminalEvent) -> bool {
    matches!(
        terminal_event,
        TerminalEvent::Key(key)
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
    )
}

fn next_outcome(
    terminal: &mut DefaultTerminal,
    app: &App,
    dialog: &mut SetupDialog,
) -> io::Result<SetupOutcome> {
    loop {
        draw(terminal, app, dialog)?;
        if !event::poll(FRAME)? {
            continue;
        }
        let terminal_event = event::read()?;
        if is_ctrl_c(&terminal_event) {
            return Ok(SetupOutcome::Quit);
        }
        match terminal_event {
            TerminalEvent::Paste(pasted) => dialog.paste(&pasted),
            TerminalEvent::Key(key) if key.kind == KeyEventKind::Press => {
                if let Some(outcome) = dialog.handle_key(key) {
                    return Ok(outcome);
                }
            }
            _ => {}
        }
    }
}

fn wait_for<T: Send + 'static>(
    terminal: &mut DefaultTerminal,
    app: &App,
    dialog: &SetupDialog,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<Option<T>> {
    let (sender, finished) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(work());
    });
    loop {
        draw(terminal, app, dialog)?;
        match finished.try_recv() {
            Ok(work_output) => return Ok(Some(work_output)),
            Err(TryRecvError::Disconnected) => {
                return Err(io::Error::other("the startup check stopped unexpectedly"));
            }
            Err(TryRecvError::Empty) => {}
        }
        if event::poll(FRAME)? && is_ctrl_c(&event::read()?) {
            return Ok(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use arbor_llm::{
        ChatResponse, Exchange, FinishReason, Fixture, LlmError, ModelInfo, Pricing,
        ScriptedClient, Usage, probe_request,
    };

    use super::*;

    fn model_info(id: &str, supported_parameters: &[&str]) -> ModelInfo {
        ModelInfo {
            id: id.to_owned(),
            context_length: 100_000,
            supported_parameters: supported_parameters
                .iter()
                .map(|parameter| (*parameter).to_owned())
                .collect(),
            pricing: Pricing {
                prompt: 0.0,
                completion: 0.0,
                cache_read: None,
            },
        }
    }

    fn probe_exchange(role: &RoleConfig, response: Result<ChatResponse, LlmError>) -> Exchange {
        Exchange {
            request: probe_request(&role.model, role.temperature),
            response,
        }
    }

    fn probe_reply(model: &str) -> ChatResponse {
        ChatResponse {
            id: "gen-probe".to_owned(),
            model: model.to_owned(),
            content: Some("OK".to_owned()),
            tool_calls: vec![],
            finish_reason: FinishReason::Length,
            usage: Usage {
                cost_usd: 0.0001,
                ..Usage::default()
            },
        }
    }

    fn report(supports_temperature: bool, supports_seed: bool) -> ProbeReport {
        ProbeReport {
            supports_temperature,
            supports_seed,
            cost_usd: 0.0001,
        }
    }

    #[test]
    fn probing_keeps_the_passes_and_tells_refusals_from_an_unreachable_openrouter() {
        let roles = Roles::recommended();
        let refusal = LlmError::BadRequest {
            status: 400,
            message: "temperature out of range".to_owned(),
        };
        let outage = LlmError::Network {
            message: "connection refused".to_owned(),
        };
        let client = ScriptedClient::new(Fixture {
            exchanges: vec![
                probe_exchange(&roles.planner, Ok(probe_reply(&roles.planner.model))),
                probe_exchange(&roles.scaffolder, Err(outage)),
                probe_exchange(&roles.writer, Err(refusal)),
            ],
            models: vec![
                model_info(&roles.planner.model, &["temperature"]),
                model_info(&roles.scaffolder.model, &["temperature"]),
                model_info(&roles.writer.model, &["temperature", "seed"]),
            ],
        });

        let unprobed = vec![
            roles.planner.clone(),
            roles.scaffolder.clone(),
            roles.writer.clone(),
        ];
        let probe_round = block_on(probe_all(&client, unprobed)).unwrap();

        assert_eq!(
            probe_round.passed,
            vec![(roles.planner.clone(), report(true, false))]
        );
        assert_eq!(probe_round.refusals.len(), 1);
        assert!(probe_round.refusals[0].contains(&roles.writer.model));
        assert!(probe_round.refusals[0].contains("temperature out of range"));
        assert_eq!(probe_round.unreachable.len(), 1);
        assert!(probe_round.unreachable[0].starts_with("Could not probe"));
        assert!(probe_round.unreachable[0].contains(&roles.scaffolder.model));
        assert_eq!(client.remaining(), 0);
    }

    #[test]
    fn the_notes_warn_about_unlisted_parameters_and_silent_clamping() {
        let mut roles = Roles::recommended();
        roles.planner.temperature = 0.7;
        roles.writer.temperature = 0.1;
        let passed = vec![
            (roles.planner.clone(), report(false, false)),
            (roles.scaffolder.clone(), report(true, false)),
            (roles.writer.clone(), report(true, false)),
        ];
        let notes = probe_notes(&roles, &passed);
        assert_eq!(notes.len(), 3);
        assert!(notes[0].starts_with("The Planner model"));
        assert!(notes[0].contains("temperature 0.7"));
        assert!(notes[1].starts_with("The Writer model"));
        assert!(notes[1].contains("seed"));
        assert_eq!(
            notes[2],
            "Probed 3 models for $0.0003. A provider may still clamp a temperature silently."
        );
    }

    #[test]
    fn the_recommended_roles_raise_no_warnings_about_themselves() {
        let roles = Roles::recommended();
        let passed = vec![
            (roles.planner.clone(), report(false, false)),
            (roles.scaffolder.clone(), report(false, false)),
            (roles.writer.clone(), report(false, false)),
        ];
        assert_eq!(
            probe_notes(&roles, &passed),
            vec!["Probed 3 models for $0.0003. A provider may still clamp a temperature silently."]
        );
    }

    #[test]
    fn continuing_unprobed_names_the_models_that_are_probed_next_run() {
        let roles = Roles::recommended();
        assert_eq!(
            unprobed_note(&[roles.planner.clone(), roles.writer.clone()]),
            "Continuing without probing anthropic/claude-opus-5.5 at 0.5, \
             anthropic/claude-haiku-5.5 at 0, so they are probed again next run."
        );
    }

    #[test]
    fn roles_outside_the_temperature_range_are_reported_before_any_probe() {
        let mut roles = Roles::recommended();
        roles.writer.temperature = 1.5;
        let problems = range_problems(&roles);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("the Writer temperature 1.5"));
    }

    #[test]
    fn a_changed_role_that_arbor_toml_sets_is_named_as_pinned() {
        let configured = Roles::recommended();
        let mut chosen = configured.clone();
        chosen.writer.temperature = 0.2;
        chosen.planner.temperature = 0.3;
        let project_role_names = vec!["writer".to_owned(), "scaffolder".to_owned()];
        assert_eq!(
            pinned_by_project(&chosen, &configured, &project_role_names),
            ["Writer"]
        );
        assert!(pinned_by_project(&configured, &configured, &project_role_names).is_empty());
    }
}
