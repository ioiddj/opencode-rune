//! The model list's Favorites, Recent and what Manage models shows, as Desktop keeps them
//! (`providers/models.tsx` `ModelState`): lists of `{ providerID, modelID }`, newest first.
//! Recent holds the last five picks; `user` holds each model Manage models showed or hid. The
//! host keeps them (Desktop's `model` key); fixtures and tests keep them in memory.

use std::collections::BTreeMap;

use serde_json::{Value, json};

const RECENT_LIMIT: usize = 5;

/// How a host keeps the prefs: their JSON body, after each change.
pub type Write = fn(String);

#[derive(Default)]
pub struct ModelPrefs {
    /// `provider:id` keys, newest first.
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    /// `provider:id` keys Manage models showed (true) or hid (false), in the order first set.
    pub user: Vec<(String, bool)>,
    /// The effort last chosen for each model, by `provider:id`: one of its efforts, or
    /// `default` for none (`ModelState.variant`, keyed `provider/model` there).
    variants: BTreeMap<String, String>,
    /// Rune-local default model (`provider/id#variant` canonical); `None` = unset (Automatic:
    /// fall back to the server-configured default). The server's config PATCH accepts only
    /// `{shell, agents}`, so this can never be persisted server-side.
    pub default_model: Option<String>,
    write: Option<Write>,
    /// Bumped on every change, so a cached model list knows when these are stale.
    version: u64,
}

fn keys(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten()
        .filter_map(|m| Some(format!("{}:{}", m["providerID"].as_str()?, m["modelID"].as_str()?)))
        .collect()
}

fn refs(keys: &[String]) -> Vec<Value> {
    keys.iter().filter_map(|k| k.split_once(':')).map(|(p, m)| json!({ "providerID": p, "modelID": m })).collect()
}

impl ModelPrefs {
    /// The prefs saved as `v` (Desktop's `ModelState`); picks and stars are kept with `write`.
    pub fn from_json(v: &Value, write: Option<Write>) -> ModelPrefs {
        let mut recent = keys(&v["recent"]);
        recent.truncate(RECENT_LIMIT);
        let user = v["user"].as_array().into_iter().flatten()
            .filter_map(|m| Some((format!("{}:{}", m["providerID"].as_str()?, m["modelID"].as_str()?), m["visibility"].as_str()? == "show")))
            .collect();
        let variants = v["variant"].as_object().into_iter().flatten()
            .filter_map(|(k, variant)| Some((k.split_once('/').map(|(p, m)| format!("{p}:{m}"))?, variant.as_str()?.to_owned())))
            .collect();
        let default_model = v["defaultModel"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        ModelPrefs { favorites: keys(&v["favorite"]), recent, user, variants, default_model, write, version: 0 }
    }

    pub fn is_favorite(&self, key: &str) -> bool {
        self.favorites.iter().any(|k| k == key)
    }

    /// Whether Manage models showed (`Some(true)`) or hid the model; none when it never did.
    pub fn visibility(&self, key: &str) -> Option<bool> {
        self.user.iter().find(|(k, _)| k == key).map(|(_, shown)| *shown)
    }

    /// Shows or hides models in the list, as Manage models' switches do.
    pub fn set_visibility<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>, shown: bool) {
        self.version = self.version.wrapping_add(1);
        for key in keys {
            match self.user.iter_mut().find(|(k, _)| k == key) {
                Some(entry) => entry.1 = shown,
                None => self.user.push((key.to_owned(), shown)),
            }
        }
        self.save();
    }

    /// Stars or unstars a model; a new favourite goes first.
    pub fn toggle_favorite(&mut self, key: &str) {
        self.version = self.version.wrapping_add(1);
        if self.is_favorite(key) {
            self.favorites.retain(|k| k != key);
        } else {
            self.favorites.insert(0, key.to_owned());
        }
        self.save();
    }

    /// A pick: first in Recent, once.
    pub fn picked(&mut self, key: &str) {
        self.version = self.version.wrapping_add(1);
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_owned());
        self.recent.truncate(RECENT_LIMIT);
        self.save();
    }

    /// The effort saved under the model `key` itself: an effort's id, or `default`.
    pub fn variant(&self, key: &str) -> Option<&str> {
        self.variants.get(key).map(String::as_str)
    }

    /// Remembers the model `key`'s effort; "" is its default (`models.tsx` `setVariant`).
    pub fn set_variant(&mut self, key: &str, variant: &str) {
        let variant = if variant.is_empty() { "default" } else { variant };
        if self.variants.get(key).is_some_and(|v| v == variant) {
            return;
        }
        self.variants.insert(key.to_owned(), variant.to_owned());
        self.version = self.version.wrapping_add(1);
        self.save();
    }

    /// Sets (or clears, with `None`) the Rune-local default model; `""` also clears.
    pub fn set_default_model(&mut self, value: Option<String>) {
        let value = value.filter(|s| !s.is_empty());
        if self.default_model == value {
            return;
        }
        self.default_model = value;
        self.version = self.version.wrapping_add(1);
        self.save();
    }

    /// Changes to `favorites`, `recent`, `user`, `variants` or `default_model` since this number last differed.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Replaces Favorites (newest first), bumping the version a cached model list keys on.
    pub fn set_favorites(&mut self, favorites: Vec<String>) {
        self.favorites = favorites;
        self.version = self.version.wrapping_add(1);
        self.save();
    }

    /// Replaces Recent (newest first), bumping the version a cached model list keys on.
    pub fn set_recent(&mut self, recent: Vec<String>) {
        self.recent = recent;
        self.version = self.version.wrapping_add(1);
        self.save();
    }

    /// Empties the lists (a fixture's fresh world), keeping the write hook and bumping the version.
    pub fn reset(&mut self) {
        let write = self.write;
        *self = ModelPrefs { write, ..Default::default() };
        self.version = self.version.wrapping_add(1);
    }

    fn save(&self) {
        let Some(write) = self.write else { return };
        let user: Vec<Value> = self.user.iter().filter_map(|(k, shown)| {
            let (p, m) = k.split_once(':')?;
            Some(json!({ "providerID": p, "modelID": m, "visibility": if *shown { "show" } else { "hide" } }))
        }).collect();
        let variant: serde_json::Map<String, Value> = self.variants.iter()
            .filter_map(|(k, variant)| Some((k.split_once(':').map(|(p, m)| format!("{p}/{m}"))?, json!(variant))))
            .collect();
        let mut body = json!({ "favorite": refs(&self.favorites), "recent": refs(&self.recent), "user": user, "variant": variant });
        if let Some(default_model) = &self.default_model {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("defaultModel".to_owned(), json!(default_model));
            }
        }
        let body = body.to_string();
        write(body);
    }
}
