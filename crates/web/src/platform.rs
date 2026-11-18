//! The few browser facilities the editor needs, with native stand-ins so the crate also
//! builds (and is linted and tested) on the host.

#[cfg(target_arch = "wasm32")]
mod imp {
    use wasm_bindgen::JsCast;

    fn window() -> Option<web_sys::Window> {
        web_sys::window()
    }

    pub fn storage_get(key: &str) -> Option<String> {
        window()?.local_storage().ok()??.get_item(key).ok()?
    }

    pub fn storage_set(key: &str, value: &str) {
        if let Some(s) = window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = s.set_item(key, value);
        }
    }

    pub fn query_param(name: &str) -> Option<String> {
        let search = window()?.location().search().ok()?;
        let search = search.trim_start_matches('?');
        search.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (k == name).then(|| {
                js_sys::decode_uri_component(v)
                    .ok()
                    .and_then(|s| s.as_string())
                    .unwrap_or_default()
            })
        })
    }

    /// The `lang` the inline script in index.html settled on (`zh-CN` or `en`).
    pub fn document_lang() -> Option<String> {
        Some(
            window()?
                .document()?
                .document_element()?
                .get_attribute("lang")
                .unwrap_or_default(),
        )
    }

    pub fn set_document_lang(lang: &str) {
        if let Some(el) = window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
        {
            let _ = el.set_attribute("lang", lang);
        }
    }

    /// Mirrors the editor's theme onto `<html data-theme>`, so the page behind the canvas and the
    /// feedback button match it; `None` follows the system.
    pub fn set_document_theme(theme: Option<&str>) {
        if let Some(el) = window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            match theme {
                Some(t) => {
                    let _ = el.dataset().set("theme", t);
                }
                None => el.dataset().delete("theme"),
            }
        }
    }

    pub fn hash_board() -> Option<String> {
        let hash = window()?.location().hash().ok()?;
        hash.trim_start_matches('#')
            .split('&')
            .find_map(|p| p.strip_prefix("board=").map(str::to_owned))
            .filter(|s| !s.is_empty())
    }

    pub fn set_hash_board(id: &str) {
        if let Some(w) = window()
            && let Ok(history) = w.history()
        {
            let url = format!("#board={id}");
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url));
        }
    }

    pub fn set_title(title: &str) {
        if let Some(d) = window().and_then(|w| w.document()) {
            d.set_title(title);
        }
    }

    /// Offers `text` as a file download.
    pub fn download(name: &str, mime: &str, text: &str) {
        let Some(doc) = window().and_then(|w| w.document()) else {
            return;
        };
        let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(text));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) else {
            return;
        };
        let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
            return;
        };
        if let Ok(a) = doc
            .create_element("a")
            .map(|e| e.unchecked_into::<web_sys::HtmlAnchorElement>())
        {
            a.set_href(&url);
            a.set_download(name);
            a.click();
        }
        let _ = web_sys::Url::revoke_object_url(&url);
    }

    /// An RFC 3339 time as `MM-DD HH:mm` in the viewer's own time zone.
    pub fn local_time(iso: &str) -> String {
        let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso));
        if d.get_time().is_nan() {
            return String::new();
        }
        format!(
            "{:02}-{:02} {:02}:{:02}",
            d.get_month() + 1,
            d.get_date(),
            d.get_hours(),
            d.get_minutes()
        )
    }

    /// The page's own origin, for building absolute API URLs.
    pub fn base_url() -> String {
        window()
            .and_then(|w| w.location().origin().ok())
            .unwrap_or_default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static STORE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    pub fn storage_get(key: &str) -> Option<String> {
        STORE.lock().ok()?.as_ref()?.get(key).cloned()
    }
    pub fn storage_set(key: &str, value: &str) {
        if let Ok(mut s) = STORE.lock() {
            s.get_or_insert_with(HashMap::new)
                .insert(key.to_owned(), value.to_owned());
        }
    }
    pub fn query_param(_: &str) -> Option<String> {
        None
    }
    pub fn document_lang() -> Option<String> {
        None
    }
    pub fn set_document_lang(_: &str) {}
    pub fn set_document_theme(_: Option<&str>) {}
    pub fn hash_board() -> Option<String> {
        None
    }
    pub fn set_hash_board(_: &str) {}
    pub fn set_title(_: &str) {}
    pub fn download(_: &str, _: &str, _: &str) {}
    pub fn local_time(iso: &str) -> String {
        iso.get(5..16).unwrap_or(iso).replace('T', " ")
    }
    pub fn base_url() -> String {
        std::env::var("WHITEBOARD_URL").unwrap_or_else(|_| "http://127.0.0.1:9160".to_owned())
    }
}

pub use imp::*;
