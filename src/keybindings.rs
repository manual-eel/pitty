use std::collections::BTreeMap;

use anyhow::{Context, anyhow, bail};
use gpui::{Action, DummyKeyboardMapper, KeyBinding, KeyBindingContextPredicate};

use crate::{
    Quit,
    session_picker::{self, ConfirmSelection, DismissPicker, SelectNext, SelectPrevious},
    terminal_view::{self, Copy, Paste},
    workspace::{
        ClosePane, FocusDown, FocusLeft, FocusRight, FocusUp, NewTab, NextTab, OpenScrollback,
        PreviousTab, SplitHorizontally, SplitVertically, SwitchToLastSession, TogglePopup,
        ToggleSessionPicker,
    },
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum Keys {
    One(String),
    Many(Vec<String>),
}

impl Keys {
    fn iter(&self) -> impl Iterator<Item = &String> {
        match self {
            Keys::One(key) => std::slice::from_ref(key).iter(),
            Keys::Many(keys) => keys.iter(),
        }
    }
}

struct Binding {
    name: &'static str,
    action: fn() -> Box<dyn Action>,
    context: Option<&'static str>,
    defaults: &'static [&'static str],
}

#[cfg(target_os = "macos")]
const COPY_DEFAULTS: &[&str] = &["cmd-c"];
#[cfg(not(target_os = "macos"))]
const COPY_DEFAULTS: &[&str] = &["cmd-c", "ctrl-shift-c"];
#[cfg(target_os = "macos")]
const PASTE_DEFAULTS: &[&str] = &["cmd-v"];
#[cfg(not(target_os = "macos"))]
const PASTE_DEFAULTS: &[&str] = &["cmd-v", "ctrl-shift-v"];

const BINDINGS: &[Binding] = &[
    Binding {
        name: "quit",
        action: || Box::new(Quit),
        context: None,
        defaults: &["cmd-q"],
    },
    Binding {
        name: "split_vertically",
        action: || Box::new(SplitVertically),
        context: None,
        defaults: &["ctrl-space v"],
    },
    Binding {
        name: "split_horizontally",
        action: || Box::new(SplitHorizontally),
        context: None,
        defaults: &["ctrl-space h"],
    },
    Binding {
        name: "close_pane",
        action: || Box::new(ClosePane),
        context: None,
        defaults: &["cmd-w"],
    },
    Binding {
        name: "new_tab",
        action: || Box::new(NewTab),
        context: None,
        defaults: &["ctrl-space w"],
    },
    Binding {
        name: "next_tab",
        action: || Box::new(NextTab),
        context: None,
        defaults: &["cmd-k"],
    },
    Binding {
        name: "previous_tab",
        action: || Box::new(PreviousTab),
        context: None,
        defaults: &["cmd-j"],
    },
    Binding {
        name: "session_picker",
        action: || Box::new(ToggleSessionPicker),
        context: None,
        defaults: &["ctrl-space f"],
    },
    Binding {
        name: "last_session",
        action: || Box::new(SwitchToLastSession),
        context: None,
        defaults: &["ctrl-space s"],
    },
    Binding {
        name: "popup",
        action: || Box::new(TogglePopup),
        context: None,
        defaults: &["ctrl-space g"],
    },
    Binding {
        name: "scrollback",
        action: || Box::new(OpenScrollback),
        context: None,
        defaults: &["ctrl-space ["],
    },
    Binding {
        name: "focus_left",
        action: || Box::new(FocusLeft),
        context: None,
        defaults: &["ctrl-h"],
    },
    Binding {
        name: "focus_down",
        action: || Box::new(FocusDown),
        context: None,
        defaults: &["ctrl-j"],
    },
    Binding {
        name: "focus_up",
        action: || Box::new(FocusUp),
        context: None,
        defaults: &["ctrl-k"],
    },
    Binding {
        name: "focus_right",
        action: || Box::new(FocusRight),
        context: None,
        defaults: &["ctrl-l"],
    },
    Binding {
        name: "copy",
        action: || Box::new(Copy),
        context: Some(terminal_view::KEY_CONTEXT),
        defaults: COPY_DEFAULTS,
    },
    Binding {
        name: "paste",
        action: || Box::new(Paste),
        context: Some(terminal_view::KEY_CONTEXT),
        defaults: PASTE_DEFAULTS,
    },
    Binding {
        name: "picker_previous",
        action: || Box::new(SelectPrevious),
        context: Some(session_picker::KEY_CONTEXT),
        defaults: &["up", "ctrl-k", "ctrl-p"],
    },
    Binding {
        name: "picker_next",
        action: || Box::new(SelectNext),
        context: Some(session_picker::KEY_CONTEXT),
        defaults: &["down", "ctrl-j", "ctrl-n"],
    },
    Binding {
        name: "picker_confirm",
        action: || Box::new(ConfirmSelection),
        context: Some(session_picker::KEY_CONTEXT),
        defaults: &["enter"],
    },
    Binding {
        name: "picker_dismiss",
        action: || Box::new(DismissPicker),
        context: Some(session_picker::KEY_CONTEXT),
        defaults: &["escape"],
    },
];

pub fn defaults() -> BTreeMap<String, Keys> {
    BINDINGS
        .iter()
        .map(|binding| {
            let keys = match binding.defaults {
                [key] => Keys::One(key.to_string()),
                keys => Keys::Many(keys.iter().map(|key| key.to_string()).collect()),
            };
            (binding.name.to_string(), keys)
        })
        .collect()
}

pub fn load(configured: &BTreeMap<String, Keys>) -> anyhow::Result<Vec<KeyBinding>> {
    if let Some(unknown) = configured
        .keys()
        .find(|name| !BINDINGS.iter().any(|binding| binding.name == name.as_str()))
    {
        let known: Vec<_> = BINDINGS.iter().map(|binding| binding.name).collect();
        bail!(
            "unknown action `{unknown}` in [keys], expected one of: {}",
            known.join(", ")
        );
    }

    let mut bindings = Vec::new();
    for binding in BINDINGS {
        let keys: Vec<&str> = match configured.get(binding.name) {
            Some(keys) => keys.iter().map(String::as_str).collect(),
            None => binding.defaults.to_vec(),
        };
        let context = binding
            .context
            .map(KeyBindingContextPredicate::parse)
            .transpose()?
            .map(Into::into);
        for keys in keys {
            if keys.trim().is_empty() {
                bail!("empty key for `{}` in [keys]", binding.name);
            }
            let key_binding = KeyBinding::load(
                keys,
                (binding.action)(),
                context.clone(),
                false,
                None,
                &DummyKeyboardMapper,
            )
            .map_err(|error| anyhow!("{error}"))
            .with_context(|| format!("invalid key `{keys}` for `{}` in [keys]", binding.name))?;
            bindings.push(key_binding);
        }
    }
    Ok(bindings)
}
