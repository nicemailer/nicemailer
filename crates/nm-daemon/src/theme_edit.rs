//! The methods of the editor of themes (`themes.md`, section 12.10):
//! `theme_catalog`, `theme_create`, `theme_duplicate`, `theme_set`,
//! `theme_unset`, `theme_rename`, `theme_delete`, `theme_export` and
//! `theme_import`.
//!
//! The work is done by `nm_engine::theme::ThemeSet` (`theme/edit.rs`); here
//! each method takes the set, runs the change on a blocking thread (it
//! reads and writes small files), pushes the events the change gave, and
//! maps a refusal to its reason of the contract.
//!
//! Lock order, as everywhere in the core: store, engine, themes, events. A
//! rename or a delete of the theme in effect writes `ui.theme` in
//! `config.toml` while it holds the set, but applies `config.toml` only
//! once the set is released ([`reload_config`] takes the store and the
//! engine first).

use std::sync::Arc;

use nm_api::{error_code, reason};
use nm_engine::theme::edit::EditError;

use crate::{Core, RpcError, reload_config};

/// A refusal of the set as an error of the contract.
fn rpc_error(e: EditError) -> RpcError {
    match e {
        EditError::Unknown(t) => RpcError::new(error_code::NOT_FOUND, reason::THEME_UNKNOWN.with("theme", t)),
        EditError::PaletteUnknown(p) => RpcError::new(error_code::NOT_FOUND, reason::PALETTE_UNKNOWN.with("palette", p)),
        EditError::BuiltinReadonly(t) => RpcError::new(error_code::INVALID_PARAMS, reason::THEME_BUILTIN_READONLY.with("theme", t)),
        EditError::NameTaken(n) => RpcError::new(error_code::INVALID_PARAMS, reason::THEME_NAME_TAKEN.with("name", n)),
        EditError::NameInvalid(n) => RpcError::new(error_code::INVALID_PARAMS, reason::THEME_NAME_INVALID.with("name", n)),
        EditError::FileInvalid { theme, detail } => {
            RpcError::new(error_code::INVALID_PARAMS, reason::THEME_FILE_INVALID.with("theme", theme).with("detail", detail))
        }
        EditError::ValueInvalid { key, detail } => {
            RpcError::new(error_code::INVALID_PARAMS, reason::THEME_VALUE_INVALID.with("key", key).with("detail", detail))
        }
        EditError::HasChildren(t) => RpcError::new(error_code::INVALID_PARAMS, reason::THEME_HAS_CHILDREN.with("themes", t.join(", "))),
        EditError::ImportInvalid(d) => RpcError::new(error_code::INVALID_PARAMS, reason::THEME_IMPORT_INVALID.with("detail", d)),
        EditError::NotWritten(d) => RpcError::new(error_code::INTERNAL_ERROR, reason::THEME_NOT_WRITTEN.with("detail", d)),
    }
}

/// Runs `change` on the set on a blocking thread, pushes its events, and
/// applies `config.toml` again if `change` wrote `ui.theme`.
///
/// `change` receives the set and a function that writes `ui.theme`, for
/// rename and delete (`ThemeSet::rename`, `ThemeSet::delete`).
async fn with_set<T: Send + 'static>(
    core: &Arc<Core>,
    change: impl FnOnce(
        &mut nm_engine::theme::ThemeSet,
        &mut dyn FnMut(&str) -> Result<(), String>,
    ) -> Result<(T, Vec<nm_api::Event>), EditError>
    + Send
    + 'static,
) -> Result<T, RpcError> {
    let core2 = core.clone();
    let config_path = core.engine.lock().unwrap().path().to_path_buf();
    let (result, config_written) = tokio::task::spawn_blocking(move || {
        let mut config_written = false;
        let mut select = |name: &str| -> Result<(), String> {
            nm_engine::config_write::update(&config_path, |text| nm_engine::config_write::set_theme(text, name))?;
            config_written = true;
            Ok(())
        };
        let outcome = {
            let mut themes = core2.themes.lock().unwrap();
            change(&mut themes, &mut select)
        };
        let result = outcome.map(|(value, events)| {
            let mut log = core2.events.lock().unwrap();
            for e in events {
                log.push(e);
            }
            value
        });
        (result, config_written)
    })
    .await
    .map_err(RpcError::internal)?;
    if config_written {
        // The set is released: the store, the engine and the set again,
        // in the order of the core.
        let core3 = core.clone();
        tokio::task::spawn_blocking(move || reload_config(&core3)).await.map_err(RpcError::internal)?;
    }
    result.map_err(rpc_error)
}

pub(crate) async fn create(core: &Arc<Core>, p: nm_api::ThemeCreateParams) -> Result<nm_api::ThemeNameResult, RpcError> {
    let name = with_set(core, move |set, _| set.create(&p.display_name, &p.extends)).await?;
    Ok(nm_api::ThemeNameResult { name })
}

pub(crate) async fn duplicate(core: &Arc<Core>, p: nm_api::ThemeDuplicateParams) -> Result<nm_api::ThemeNameResult, RpcError> {
    let name = with_set(core, move |set, _| set.duplicate(&p.name, &p.display_name)).await?;
    Ok(nm_api::ThemeNameResult { name })
}

/// `theme_set`: answers the theme as it now is, which the editor shows.
pub(crate) async fn set(core: &Arc<Core>, p: nm_api::ThemeSetParams) -> Result<nm_api::ThemeView, RpcError> {
    let name = p.name.clone();
    let values: Vec<(String, serde_json::Value)> = p.values.into_iter().map(|v| (v.key, v.value)).collect();
    with_set(core, move |set, _| set.set(&p.name, &values).map(|e| ((), e))).await?;
    view_of(core, &name)
}

/// `theme_unset`: answers the theme as it now is.
pub(crate) async fn unset(core: &Arc<Core>, p: nm_api::ThemeUnsetParams) -> Result<nm_api::ThemeView, RpcError> {
    let name = p.name.clone();
    with_set(core, move |set, _| set.unset(&p.name, &p.keys).map(|e| ((), e))).await?;
    view_of(core, &name)
}

/// Converts optional `(light, dark)` palette names from RPC params into an
/// `Option<PaletteRef>`: both `None` clears the palette, one `Some` applies
/// that palette to both appearances, and both `Some` sets light and dark
/// independently.
fn palette_ref_from_params(light: Option<String>, dark: Option<String>) -> Option<nm_engine::theme::palette::PaletteRef> {
    match (light, dark) {
        (None, None) => None,
        (Some(l), Some(d)) => Some(nm_engine::theme::palette::PaletteRef { light: l, dark: d }),
        (Some(l), None) => Some(nm_engine::theme::palette::PaletteRef { light: l.clone(), dark: l }),
        (None, Some(d)) => Some(nm_engine::theme::palette::PaletteRef { light: d.clone(), dark: d }),
    }
}

/// `theme_set_palette`: assigns (or clears) a palette on a user theme and
/// resets any manual `[colors]` overrides on that theme. Answers the theme as
/// it now is.
pub(crate) async fn set_palette(core: &Arc<Core>, p: nm_api::ThemeSetPaletteParams) -> Result<nm_api::ThemeView, RpcError> {
    let name = p.name.clone();
    let pref = palette_ref_from_params(p.light, p.dark);
    with_set(core, move |set, _| set.set_palette(&p.name, pref).map(|e| ((), e))).await?;
    view_of(core, &name)
}

/// `config_set_palette`: applies a color palette to the active theme from the
/// Show menu (`v` `p`) or CLI (`nicemailer palette set`).
///
/// - When the active theme is a **user theme**, writes `palette` directly in
///   its file (resetting its manual `[colors]` overrides) and clears any
///   leftover `ui.palette` override in `config.toml`.
/// - When the active theme is **built in** (read-only), stores the choice in
///   `ui.palette` of `config.toml` (or removes `ui.palette` when both `light`
///   and `dark` are omitted).
pub(crate) async fn config_set_palette(core: &Arc<Core>, p: nm_api::ConfigSetPaletteParams) -> Result<nm_api::ThemeView, RpcError> {
    let pref = palette_ref_from_params(p.light, p.dark);
    let (selected, has_ui_palette) = {
        let themes = core.themes.lock().unwrap();
        if let Some(ref pr) = pref {
            if !themes.palettes().is_valid(&pr.light) {
                return Err(rpc_error(EditError::PaletteUnknown(pr.light.clone())));
            }
            if !themes.palettes().is_valid(&pr.dark) {
                return Err(rpc_error(EditError::PaletteUnknown(pr.dark.clone())));
            }
        }
        (themes.selected().to_string(), themes.ui_palette().is_some())
    };

    if !nm_engine::theme::is_builtin(&selected) {
        let theme_name = selected.clone();
        with_set(core, move |set, _| set.set_palette(&theme_name, pref).map(|e| ((), e))).await?;
        if has_ui_palette {
            let path = core.engine.lock().unwrap().path().to_path_buf();
            let core2 = core.clone();
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                nm_engine::config_write::update(&path, |text| nm_engine::config_write::set_palette(text, None))?;
                reload_config(&core2);
                Ok(())
            })
            .await
            .map_err(RpcError::internal)?
            .map_err(|e| RpcError::new(error_code::INVALID_PARAMS, reason::CONFIG_NOT_WRITTEN.with("detail", e)))?;
        }
        return Ok(core.themes.lock().unwrap().view());
    }

    let path = core.engine.lock().unwrap().path().to_path_buf();
    let core2 = core.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        nm_engine::config_write::update(&path, |text| nm_engine::config_write::set_palette(text, pref.as_ref()))?;
        reload_config(&core2);
        Ok(())
    })
    .await
    .map_err(RpcError::internal)?
    .map_err(|e| RpcError::new(error_code::INVALID_PARAMS, reason::CONFIG_NOT_WRITTEN.with("detail", e)))?;
    Ok(core.themes.lock().unwrap().view())
}

pub(crate) async fn rename(core: &Arc<Core>, p: nm_api::ThemeRenameParams) -> Result<nm_api::ThemeNameResult, RpcError> {
    let name = with_set(core, move |set, select| set.rename(&p.name, &p.display_name, select)).await?;
    Ok(nm_api::ThemeNameResult { name })
}

pub(crate) async fn delete(core: &Arc<Core>, p: nm_api::ThemeDeleteParams) -> Result<(), RpcError> {
    let trash = nm_engine::theme::edit::trash_dir();
    with_set(core, move |set, select| set.delete(&p.name, &trash, select).map(|e| ((), e))).await
}

pub(crate) async fn export(core: &Arc<Core>, p: nm_api::ThemeExportParams) -> Result<nm_api::ThemeExportResult, RpcError> {
    with_set(core, move |set, _| set.export(&p.name, p.flatten).map(|r| (r, Vec::new()))).await
}

pub(crate) async fn import(core: &Arc<Core>, p: nm_api::ThemeImportParams) -> Result<nm_api::ThemeNameResult, RpcError> {
    let name = with_set(core, move |set, _| set.import(&p.text, &p.file_name)).await?;
    Ok(nm_api::ThemeNameResult { name })
}

/// `theme_get`: the theme in effect, or the one asked for.
pub(crate) fn get(core: &Arc<Core>, p: nm_api::ThemeGetParams) -> Result<nm_api::ThemeView, RpcError> {
    match p.name {
        None => Ok(core.themes.lock().unwrap().view()),
        Some(name) => view_of(core, &name),
    }
}

fn view_of(core: &Arc<Core>, name: &str) -> Result<nm_api::ThemeView, RpcError> {
    let themes = core.themes.lock().unwrap();
    if !themes.exists(name) {
        return Err(rpc_error(EditError::Unknown(name.into())));
    }
    themes.view_of(name).map_err(|p| {
        RpcError::new(error_code::INVALID_PARAMS, reason::THEME_FILE_INVALID.with("theme", name).with("detail", p.to_string()))
    })
}

/// Turns the files of the built-in themes from before December 2026 into
/// themes of the user (`themes.md`, section 12.11), and keeps `ui.theme` on
/// the theme a file became: nothing looks different. Called at start, before
/// `config.toml` and the themes are read. Returns what `theme_get` says once.
pub(crate) fn migrate_at_start(config_path: &std::path::Path) -> Vec<String> {
    let dir = nm_engine::theme::dir(config_path);
    let mut notices = Vec::new();
    for done in nm_engine::theme::edit::migrate_builtin_files(&dir, &nm_engine::theme::edit::trash_dir()) {
        match done {
            Ok(m) => {
                match &m.name {
                    None => eprintln!("thème : themes/{}.toml ne changeait rien, mis à la Corbeille", m.builtin),
                    Some(name) => {
                        eprintln!("thème : themes/{}.toml devient le thème {name}", m.builtin)
                    }
                }
                if let Some(name) = m.name.as_ref().filter(|_| !m.refused) {
                    match nm_engine::config_write::replace_theme(config_path, &m.builtin, name) {
                        Ok(true) => eprintln!("config : ui.theme = \"{name}\" écrit dans {}", config_path.display()),
                        Ok(false) => {}
                        Err(e) => eprintln!("config : ui.theme non écrit ({e})"),
                    }
                }
                notices.extend(m.notice());
            }
            Err(e) => eprintln!("thème : migration impossible ({e})"),
        }
    }
    notices
}
