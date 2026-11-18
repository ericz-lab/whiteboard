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

    fn blob_of(bytes: &[u8], mime: &str) -> Option<web_sys::Blob> {
        let arr = js_sys::Uint8Array::from(bytes);
        let parts = js_sys::Array::of1(&arr);
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).ok()
    }

    /// Opens the file chooser for one image; `done` gets its bytes and type.
    pub fn pick_image(done: impl FnOnce(Vec<u8>, String) + 'static) {
        let Some(doc) = window().and_then(|w| w.document()) else {
            return;
        };
        let Ok(input) = doc
            .create_element("input")
            .map(|e| e.unchecked_into::<web_sys::HtmlInputElement>())
        else {
            return;
        };
        input.set_type("file");
        input.set_accept("image/png,image/jpeg,image/gif,image/webp");
        let picked = input.clone();
        let on_change = wasm_bindgen::closure::Closure::once_into_js(move || {
            let Some(file) = picked.files().and_then(|f| f.get(0)) else {
                return;
            };
            let mime = file.type_();
            wasm_bindgen_futures::spawn_local(async move {
                let Ok(buf) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await
                else {
                    return;
                };
                done(js_sys::Uint8Array::new(&buf).to_vec(), mime);
            });
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.click();
    }

    /// Calls `got` with each picture pasted into the page. egui passes on only pasted text, so
    /// pictures are taken from the paste event here.
    pub fn listen_image_paste(got: impl Fn(Vec<u8>, String) + 'static) {
        let Some(doc) = window().and_then(|w| w.document()) else {
            return;
        };
        let got = std::rc::Rc::new(got);
        let on_paste = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::ClipboardEvent)>::new(
            move |e: web_sys::ClipboardEvent| {
                let Some(items) = e.clipboard_data().map(|d| d.items()) else {
                    return;
                };
                for i in 0..items.length() {
                    let Some(item) = items.get(i) else { continue };
                    let mime = item.type_();
                    if item.kind() != "file" || !mime.starts_with("image/") {
                        continue;
                    }
                    let Ok(Some(file)) = item.get_as_file() else {
                        continue;
                    };
                    e.prevent_default();
                    let got = got.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        if let Ok(buf) =
                            wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await
                        {
                            got(js_sys::Uint8Array::new(&buf).to_vec(), mime);
                        }
                    });
                    return;
                }
            },
        );
        let _ = doc.add_event_listener_with_callback("paste", on_paste.as_ref().unchecked_ref());
        on_paste.forget();
    }

    /// Decodes an image with the browser's own decoders, down to at most `max` pixels a side.
    pub fn decode_image(
        bytes: Vec<u8>,
        mime: String,
        max: u32,
        done: impl FnOnce(Option<(usize, usize, Vec<u8>)>) + 'static,
    ) {
        wasm_bindgen_futures::spawn_local(async move {
            let decoded = async {
                let blob = blob_of(&bytes, &mime)?;
                let w = window()?;
                let promise = w.create_image_bitmap_with_blob(&blob).ok()?;
                let bitmap: web_sys::ImageBitmap = wasm_bindgen_futures::JsFuture::from(promise)
                    .await
                    .ok()?
                    .dyn_into()
                    .ok()?;
                let (bw, bh) = (bitmap.width().max(1), bitmap.height().max(1));
                let k = (max as f64 / bw.max(bh) as f64).min(1.0);
                let (cw, ch) = (
                    ((bw as f64 * k).round() as u32).max(1),
                    ((bh as f64 * k).round() as u32).max(1),
                );
                let canvas: web_sys::HtmlCanvasElement = w
                    .document()?
                    .create_element("canvas")
                    .ok()?
                    .dyn_into()
                    .ok()?;
                canvas.set_width(cw);
                canvas.set_height(ch);
                let g: web_sys::CanvasRenderingContext2d =
                    canvas.get_context("2d").ok()??.dyn_into().ok()?;
                g.draw_image_with_image_bitmap_and_dw_and_dh(
                    &bitmap, 0.0, 0.0, cw as f64, ch as f64,
                )
                .ok()?;
                let data = g.get_image_data(0.0, 0.0, cw as f64, ch as f64).ok()?;
                Some((cw as usize, ch as usize, data.data().0))
            }
            .await;
            done(decoded);
        });
    }

    /// Renders an SVG to a PNG at `scale` and offers it as a download.
    pub fn download_png(name: &str, svg: &str, width: f32, height: f32, scale: f32) {
        let Some(w) = window() else { return };
        let Some(doc) = w.document() else { return };
        let Some(blob) = blob_of(svg.as_bytes(), "image/svg+xml") else {
            return;
        };
        let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
            return;
        };
        let Ok(img) = web_sys::HtmlImageElement::new() else {
            return;
        };
        let name = name.to_owned();
        let (cw, ch) = (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        );
        let loaded = img.clone();
        let src = url.clone();
        let on_load = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&src);
            let Ok(canvas) = doc
                .create_element("canvas")
                .map(|e| e.unchecked_into::<web_sys::HtmlCanvasElement>())
            else {
                return;
            };
            canvas.set_width(cw);
            canvas.set_height(ch);
            let Some(g) = canvas
                .get_context("2d")
                .ok()
                .flatten()
                .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
            else {
                return;
            };
            if g.draw_image_with_html_image_element_and_dw_and_dh(
                &loaded, 0.0, 0.0, cw as f64, ch as f64,
            )
            .is_err()
            {
                return;
            }
            if let Ok(data_url) = canvas.to_data_url_with_type("image/png")
                && let Ok(a) = doc
                    .create_element("a")
                    .map(|e| e.unchecked_into::<web_sys::HtmlAnchorElement>())
            {
                a.set_href(&data_url);
                a.set_download(&name);
                a.click();
            }
        });
        img.set_onload(Some(on_load.unchecked_ref()));
        img.set_src(&url);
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
    pub fn pick_image(_: impl FnOnce(Vec<u8>, String) + 'static) {}
    pub fn listen_image_paste(_: impl Fn(Vec<u8>, String) + 'static) {}
    pub fn decode_image(
        _: Vec<u8>,
        _: String,
        _: u32,
        done: impl FnOnce(Option<(usize, usize, Vec<u8>)>) + 'static,
    ) {
        done(None);
    }
    pub fn download_png(_: &str, _: &str, _: f32, _: f32, _: f32) {}
}

pub use imp::*;
