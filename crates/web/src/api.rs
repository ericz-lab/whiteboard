//! The server API, as messages: each call returns at once and its answer arrives later on the
//! channel the app drains every frame.

use std::sync::mpsc::{Receiver, Sender, channel};

use board_core::Document;
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Debug, Deserialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub shapes: i64,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub doc: Document,
}

#[derive(Debug)]
pub enum Saved {
    Ok { revision: i64 },
    Conflict,
    Failed(String),
}

#[derive(Debug)]
pub enum Msg {
    Boards(Result<Vec<Summary>, String>),
    Opened(Result<Board, String>),
    Saved {
        id: String,
        sent_at: u64,
        result: Saved,
    },
    Deleted(Result<String, String>),
    Font(Result<Vec<u8>, String>),
    /// A file the viewer chose or dropped, to upload and place.
    Picked {
        bytes: Vec<u8>,
        mime: String,
        at: Option<egui::Pos2>,
    },
    /// An upload's answer; the bytes come back too so the picture shows without a fetch.
    Uploaded {
        result: Result<Uploaded, String>,
        bytes: Vec<u8>,
        mime: String,
        at: Option<egui::Pos2>,
    },
    /// A picture's bytes, fetched for a board that shows it.
    AssetBytes {
        id: String,
        result: Result<(Vec<u8>, String), String>,
    },
    /// A picture decoded to RGBA by the browser (width, height, pixels), or not.
    Decoded {
        id: String,
        image: Option<(usize, usize, Vec<u8>)>,
    },
}

#[derive(Clone, Debug, Deserialize)]
pub struct Uploaded {
    pub id: String,
    pub width: f32,
    pub height: f32,
}

pub struct Api {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    base: String,
}

#[derive(Deserialize)]
struct BoardsBody {
    boards: Vec<Summary>,
}
#[derive(Deserialize)]
struct BoardBody {
    board: Board,
}
#[derive(Deserialize)]
struct SavedBody {
    revision: i64,
}

fn with_json(mut req: ehttp::Request) -> ehttp::Request {
    req.headers.insert("Content-Type", "application/json");
    req
}

fn body<T: for<'de> Deserialize<'de>>(res: ehttp::Result<ehttp::Response>) -> Result<T, String> {
    let res = res?;
    if !res.ok {
        return Err(format!("HTTP {}", res.status));
    }
    serde_json::from_slice(&res.bytes).map_err(|e| e.to_string())
}

impl Api {
    pub fn new(ctx: egui::Context, base: String) -> Api {
        let (tx, rx) = channel();
        Api { tx, rx, ctx, base }
    }

    pub fn poll(&self) -> Option<Msg> {
        self.rx.try_recv().ok()
    }

    /// Posts a message from a browser callback into the app's queue.
    pub fn poster(&self) -> impl Fn(Msg) + Clone + 'static {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        move |m| {
            let _ = tx.send(m);
            ctx.request_repaint();
        }
    }

    pub fn upload(&self, bytes: Vec<u8>, mime: String, at: Option<egui::Pos2>) {
        let mut req = ehttp::Request::post(format!("{}/api/assets", self.base), bytes.clone());
        req.headers.insert("Content-Type", mime.clone());
        self.send(req, move |r| Msg::Uploaded {
            result: body::<Uploaded>(r),
            bytes,
            mime,
            at,
        });
    }

    pub fn asset(&self, id: &str) {
        let id = id.to_owned();
        self.send(
            ehttp::Request::get(format!("{}/api/assets/{id}", self.base)),
            move |r| Msg::AssetBytes {
                id,
                result: match r {
                    Ok(res) if res.ok => {
                        let mime = res
                            .content_type()
                            .unwrap_or("application/octet-stream")
                            .to_owned();
                        Ok((res.bytes, mime))
                    }
                    Ok(res) => Err(format!("HTTP {}", res.status)),
                    Err(e) => Err(e),
                },
            },
        );
    }

    fn send(
        &self,
        req: ehttp::Request,
        map: impl 'static + Send + FnOnce(ehttp::Result<ehttp::Response>) -> Msg,
    ) {
        // ehttp omits cookies unless told otherwise, unlike the browser's own fetch. Behind an
        // access proxy (Cloudflare Access in front of the space router) every call without the
        // session cookie is redirected to a login page and fails.
        #[cfg(target_arch = "wasm32")]
        let req = req.with_credentials(ehttp::Credentials::SameOrigin);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        ehttp::fetch(req, move |res| {
            let _ = tx.send(map(res));
            ctx.request_repaint();
        });
    }

    pub fn list(&self) {
        self.send(
            ehttp::Request::get(format!("{}/api/boards", self.base)),
            |r| Msg::Boards(body::<BoardsBody>(r).map(|b| b.boards)),
        );
    }

    pub fn open(&self, id: &str) {
        self.send(
            ehttp::Request::get(format!("{}/api/boards/{id}", self.base)),
            |r| Msg::Opened(body::<BoardBody>(r).map(|b| b.board)),
        );
    }

    /// Creates a board and opens it.
    pub fn create(&self, name: &str) {
        let req = with_json(ehttp::Request::post(
            format!("{}/api/boards", self.base),
            json!({ "name": name }).to_string().into_bytes(),
        ));
        self.send(req, |r| Msg::Opened(body::<BoardBody>(r).map(|b| b.board)));
    }

    /// Saves the document and/or name over `revision`. `sent_at` tags the answer so the app
    /// knows which edit it confirms.
    pub fn save(
        &self,
        id: &str,
        revision: i64,
        name: Option<&str>,
        doc: Option<&Document>,
        sent_at: u64,
    ) {
        let mut payload = json!({ "revision": revision });
        if let Some(n) = name {
            payload["name"] = json!(n);
        }
        if let Some(d) = doc {
            payload["doc"] = serde_json::to_value(d).unwrap_or_default();
        }
        let req = with_json(ehttp::Request::put(
            format!("{}/api/boards/{id}", self.base),
            payload.to_string().into_bytes(),
        ));
        let id = id.to_owned();
        self.send(req, move |r| {
            let result = match r {
                Ok(res) if res.status == 409 => Saved::Conflict,
                Ok(res) if res.ok => match serde_json::from_slice::<SavedBody>(&res.bytes) {
                    Ok(b) => Saved::Ok {
                        revision: b.revision,
                    },
                    Err(e) => Saved::Failed(e.to_string()),
                },
                Ok(res) => Saved::Failed(format!("HTTP {}", res.status)),
                Err(e) => Saved::Failed(e),
            };
            Msg::Saved {
                id,
                sent_at,
                result,
            }
        });
    }

    pub fn delete(&self, id: &str) {
        let id_owned = id.to_owned();
        self.send(
            ehttp::Request::delete(&format!("{}/api/boards/{id}", self.base)),
            move |r| {
                Msg::Deleted(match r {
                    Ok(res) if res.ok => Ok(id_owned),
                    Ok(res) => Err(format!("HTTP {}", res.status)),
                    Err(e) => Err(e),
                })
            },
        );
    }

    pub fn font(&self, path: &str) {
        self.send(ehttp::Request::get(format!("{}/{path}", self.base)), |r| {
            Msg::Font(match r {
                Ok(res) if res.ok => Ok(res.bytes),
                Ok(res) => Err(format!("HTTP {}", res.status)),
                Err(e) => Err(e),
            })
        });
    }
}
