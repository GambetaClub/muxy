use std::collections::HashSet;

use muxy_core::shortcuts::{ALL, WORKSPACE_CLIPBOARD_CONTEXT};

use super::{COMMANDS, Label, Palette};

fn bound_outside_the_table(id: &str) -> bool {
    id.starts_with("select_tab")
        || id.starts_with("select_project")
        || ["copy", "paste"].contains(&id)
}

#[test]
fn every_command_has_one_id_and_a_shortcut_slot() {
    let mut ids = HashSet::new();
    let mut shortcuts = HashSet::new();
    for row in COMMANDS {
        assert!(
            ids.insert(row.palette_id),
            "{} is listed twice",
            row.palette_id
        );
        let Some(shortcut) = row.shortcut else {
            assert_eq!(
                row.palette_id, "open_about",
                "{} can't be bound",
                row.palette_id
            );
            continue;
        };
        assert_eq!(row.palette_id, shortcut.name());
        assert!(
            shortcuts.insert(shortcut.name()),
            "{} is bound twice",
            row.palette_id
        );
    }
}

#[test]
fn every_command_the_palette_or_a_menu_shows_has_a_title() {
    for row in COMMANDS {
        let untitled = matches!(row.label, Label::None);
        assert!(
            !untitled || row.palette == Palette::Hidden,
            "{} has no title",
            row.palette_id
        );
    }
}

#[test]
fn every_workspace_shortcut_starts_as_a_command() {
    let scopes = [
        None,
        Some("WorkspaceTabs"),
        Some(WORKSPACE_CLIPBOARD_CONTEXT),
    ];
    for shortcut in ALL {
        if !shortcut
            .contexts
            .iter()
            .any(|context| scopes.contains(context))
            || bound_outside_the_table(shortcut.id)
        {
            continue;
        }
        assert!(
            COMMANDS
                .iter()
                .any(|row| row.shortcut.is_some_and(|id| id.name() == shortcut.id)),
            "{} has a shortcut but no command",
            shortcut.id
        );
    }
}

#[cfg(target_os = "macos")]
#[allow(clippy::too_many_lines, reason = "One row per cmux key")]
#[test]
fn every_cmux_key_runs_its_gambeterm_action_in_a_terminal() {
    use gpui::{Action, KeyContext, Keystroke};
    use muxy_app_core::settings::{Keymap, TerminalAction, TerminalBindings};

    use crate::views::workspace::{self as w, SelectProject, SelectTab};

    let keymap = gpui::Keymap::new(super::super::workspace_bindings(&Keymap::default()));
    let mut terminal = [
        KeyContext::new_with_defaults(),
        KeyContext::default(),
        KeyContext::default(),
    ];
    terminal[1].add("WorkspaceTabs");
    terminal[2].add("TerminalPane");
    let mut picker = terminal.clone();
    picker[2] = KeyContext::default();
    picker[2].add("Picker");
    let mut table: Vec<(&str, &[KeyContext], Box<dyn Action>)> = vec![
        ("cmd-,", &terminal, Box::new(w::OpenSettings)),
        ("cmd-<", &terminal, Box::new(w::ReloadConfiguration)),
        ("cmd-shift-p", &terminal, Box::new(w::ToggleCommandPalette)),
        ("ctrl-n", &picker, Box::new(muxy_ui::picker::SelectNext)),
        ("ctrl-p", &picker, Box::new(muxy_ui::picker::SelectPrevious)),
        ("cmd-shift-n", &terminal, Box::new(w::NewWindow)),
        ("cmd-ctrl-w", &terminal, Box::new(w::CloseWindow)),
        ("cmd-ctrl-f", &terminal, Box::new(w::ToggleFullScreen)),
        ("cmd-alt-f", &terminal, Box::new(w::ToggleFullScreen)),
        ("cmd-shift-o", &terminal, Box::new(w::ExistingTerminals)),
        ("cmd-q", &terminal, Box::new(w::Quit)),
        ("cmd-b", &terminal, Box::new(w::ToggleSidebar)),
        ("cmd-n", &terminal, Box::new(w::NewHomeTab)),
        ("cmd-ctrl-alt-n", &terminal, Box::new(w::NewTabInProject)),
        ("cmd-o", &terminal, Box::new(w::AddProject)),
        ("cmd-p", &terminal, Box::new(w::SwitchProject)),
        ("cmd-ctrl-]", &terminal, Box::new(w::NextProject)),
        ("cmd-ctrl-[", &terminal, Box::new(w::PreviousProject)),
        ("cmd-[", &terminal, Box::new(w::NavigateBack)),
        ("cmd-]", &terminal, Box::new(w::NavigateForward)),
        ("cmd-shift-w", &terminal, Box::new(w::ClosePane)),
        ("cmd-t", &terminal, Box::new(w::NewTab)),
        ("cmd->", &terminal, Box::new(w::NewTab)),
        ("cmd-}", &terminal, Box::new(w::NextTab)),
        ("cmd-{", &terminal, Box::new(w::PreviousTab)),
        ("ctrl-tab", &terminal, Box::new(w::NextTab)),
        ("ctrl-shift-tab", &terminal, Box::new(w::PreviousTab)),
        ("cmd-alt-{", &terminal, Box::new(w::MoveTabLeft)),
        ("cmd-alt-}", &terminal, Box::new(w::MoveTabRight)),
        ("cmd-r", &terminal, Box::new(w::RenameTab)),
        ("cmd-w", &terminal, Box::new(w::CloseTab)),
        ("cmd-\"", &terminal, Box::new(w::CloseTab)),
        ("cmd-alt-t", &terminal, Box::new(w::CloseOtherTabs)),
        (
            "cmd-shift-r",
            &terminal,
            Box::new(muxy_ui::text_input::Copy),
        ),
        ("cmd-alt-left", &terminal, Box::new(w::FocusPaneLeft)),
        ("cmd-alt-right", &terminal, Box::new(w::FocusPaneRight)),
        ("cmd-alt-up", &terminal, Box::new(w::FocusPaneUp)),
        ("cmd-alt-down", &terminal, Box::new(w::FocusPaneDown)),
        ("cmd-d", &terminal, Box::new(w::SplitRight)),
        ("cmd-shift-d", &terminal, Box::new(w::SplitDown)),
        ("cmd-shift-enter", &terminal, Box::new(w::ToggleZoomPane)),
        ("cmd-ctrl-=", &terminal, Box::new(w::IncreaseFontSize)),
        ("cmd-ctrl--", &terminal, Box::new(w::DecreaseFontSize)),
        ("cmd-ctrl-0", &terminal, Box::new(w::ResetFontSize)),
        ("cmd-ctrl-+", &terminal, Box::new(w::EqualizeSplits)),
        ("ctrl-shift-h", &terminal, Box::new(w::ResizePaneLeft)),
        ("ctrl-shift-l", &terminal, Box::new(w::ResizePaneRight)),
        ("ctrl-shift-k", &terminal, Box::new(w::ResizePaneUp)),
        ("ctrl-shift-j", &terminal, Box::new(w::ResizePaneDown)),
        ("cmd-f", &terminal, Box::new(w::Find)),
        ("cmd-g", &terminal, Box::new(w::FindNext)),
        ("cmd-alt-g", &terminal, Box::new(w::FindPrevious)),
    ];
    let digits = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let projects = digits.map(|digit| format!("cmd-{digit}"));
    let tabs = digits.map(|digit| format!("ctrl-{digit}"));
    for index in 0..9 {
        table.push((
            &projects[index],
            &terminal,
            Box::new(SelectProject { index }),
        ));
        table.push((&tabs[index], &terminal, Box::new(SelectTab { index })));
    }
    for (key, contexts, expected) in table {
        let keystroke = Keystroke::parse(key).expect("keystroke");
        let (bindings, _) = keymap.bindings_for_input(&[keystroke], contexts);
        let action = bindings.first().map(gpui::KeyBinding::action);
        assert!(
            action.is_some_and(|action| action.partial_eq(&*expected)),
            "{key} runs {:?}, not {}",
            action.map(Action::name),
            expected.name()
        );
    }
    let delete_line = Keystroke::parse("cmd-backspace").expect("keystroke");
    assert!(
        keymap
            .bindings_for_input(&[delete_line], &terminal)
            .0
            .is_empty()
    );
    assert_eq!(
        TerminalBindings::default().action(&"cmd-backspace".parse().expect("chord")),
        Some(&TerminalAction::Text(b"\x15".to_vec()))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ctrl_tab_switches_tabs_after_the_tab_keys_are_rebound() {
    use gpui::{Action, KeyContext, Keystroke};
    use muxy_app_core::settings::Keymap;

    use crate::views::workspace as w;

    let rebound = Keymap::default()
        .with_binding("next_tab", Some("cmd-]".parse().expect("chord")))
        .and_then(|keymap| {
            keymap.with_binding("previous_tab", Some("cmd-[".parse().expect("chord")))
        })
        .expect("keymap");
    let keymap = gpui::Keymap::new(super::super::workspace_bindings(&rebound));
    let mut terminal = [
        KeyContext::new_with_defaults(),
        KeyContext::default(),
        KeyContext::default(),
    ];
    terminal[1].add("WorkspaceTabs");
    terminal[2].add("TerminalPane");
    let table: [(&str, Box<dyn Action>); 4] = [
        ("cmd-]", Box::new(w::NextTab)),
        ("cmd-[", Box::new(w::PreviousTab)),
        ("ctrl-tab", Box::new(w::NextTab)),
        ("ctrl-shift-tab", Box::new(w::PreviousTab)),
    ];
    for (key, expected) in table {
        let keystroke = Keystroke::parse(key).expect("keystroke");
        let (bindings, _) = keymap.bindings_for_input(&[keystroke], &terminal);
        let action = bindings.first().map(gpui::KeyBinding::action);
        assert!(
            action.is_some_and(|action| action.partial_eq(&*expected)),
            "{key} runs {:?}, not {}",
            action.map(Action::name),
            expected.name()
        );
    }
}
