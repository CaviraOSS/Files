use serde::Serialize;
use serde_json::Value;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

pub type EventCallback = Arc<dyn Fn(&str, &Value) + Send + Sync + 'static>;

#[derive(Clone)]
pub struct AppHandle {
    listeners: Arc<Mutex<Vec<EventCallback>>>,
    on_exit: Arc<Mutex<Option<Arc<dyn Fn(i32) + Send + Sync + 'static>>>>,
}

impl Default for AppHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl AppHandle {
    pub fn new() -> Self {
        Self {
            listeners: Arc::new(Mutex::new(Vec::new())),
            on_exit: Arc::new(Mutex::new(None)),
        }
    }

    pub fn subscribe<F>(&self, f: F)
    where
        F: Fn(&str, &Value) + Send + Sync + 'static,
    {
        if let Ok(mut list) = self.listeners.lock() {
            list.push(Arc::new(f));
        }
    }

    pub fn set_exit_handler<F>(&self, f: F)
    where
        F: Fn(i32) + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.on_exit.lock() {
            *slot = Some(Arc::new(f));
        }
    }

    pub fn exit(&self, code: i32) {
        if let Ok(slot) = self.on_exit.lock() {
            if let Some(cb) = slot.as_ref() {
                cb(code);
                return;
            }
        }
        std::process::exit(code);
    }
}

pub trait Emitter {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), String>;
}

impl Emitter for AppHandle {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), String> {
        let val = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        let cbs = self
            .listeners
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default();
        for cb in cbs {
            cb(event, &val);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct State<'r, T>(&'r T);

impl<'r, T> State<'r, T> {
    pub fn new(inner: &'r T) -> Self {
        Self(inner)
    }

    pub fn inner(&self) -> &'r T {
        self.0
    }
}

impl<'r, T> Deref for State<'r, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.0
    }
}

pub mod http {
    use std::collections::HashMap;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StatusCode(pub u16);

    impl StatusCode {
        pub const OK: Self = Self(200);
        pub const PARTIAL_CONTENT: Self = Self(206);
        pub const BAD_REQUEST: Self = Self(400);
        pub const FORBIDDEN: Self = Self(403);
        pub const NOT_FOUND: Self = Self(404);
        pub const RANGE_NOT_SATISFIABLE: Self = Self(416);
        pub const INTERNAL_SERVER_ERROR: Self = Self(500);
        pub const NO_CONTENT: Self = Self(204);
    }

    pub struct Uri(String);

    impl Uri {
        pub fn path(&self) -> &str {
            let no_scheme = self.0.split_once("://").map(|(_, r)| r).unwrap_or(&self.0);
            let after_host = no_scheme.find('/').map(|i| &no_scheme[i..]).unwrap_or("/");
            after_host.split('?').next().unwrap_or(after_host)
        }

        pub fn query(&self) -> Option<&str> {
            self.0.split_once('?').map(|(_, q)| q.split('#').next().unwrap_or(q))
        }
    }

    pub struct Request<T> {
        method: String,
        uri: Uri,
        headers: Headers,
        body: T,
    }

    impl<T> Request<T> {
        pub fn with_parts(method: String, uri: String, headers: HashMap<String, String>, body: T) -> Self {
            Self {
                method,
                uri: Uri(uri),
                headers: Headers(headers),
                body,
            }
        }

        pub fn method(&self) -> &str {
            &self.method
        }

        pub fn uri(&self) -> &Uri {
            &self.uri
        }

        pub fn body(&self) -> &T {
            &self.body
        }

        pub fn headers(&self) -> &Headers {
            &self.headers
        }
    }

    pub struct Headers(HashMap<String, String>);

    impl Headers {
        pub fn get(&self, key: &str) -> Option<HeaderRef<'_>> {
            let lk = key.to_ascii_lowercase();
            self.0.get(&lk).map(|s| HeaderRef(s.as_str()))
        }
    }

    pub struct HeaderRef<'a>(&'a str);

    impl<'a> HeaderRef<'a> {
        pub fn to_str(&self) -> Result<&'a str, ()> {
            Ok(self.0)
        }
    }

    pub struct Response<T> {
        pub status: StatusCode,
        pub headers: Vec<(String, String)>,
        pub body: T,
    }

    impl Response<Vec<u8>> {
        pub fn builder() -> ResponseBuilder {
            ResponseBuilder {
                status: StatusCode::OK,
                headers: Vec::new(),
            }
        }
    }

    pub struct ResponseBuilder {
        status: StatusCode,
        headers: Vec<(String, String)>,
    }

    impl ResponseBuilder {
        pub fn status(mut self, status: StatusCode) -> Self {
            self.status = status;
            self
        }

        pub fn header(mut self, key: &str, val: impl ToString) -> Self {
            self.headers.push((key.to_string(), val.to_string()));
            self
        }

        pub fn body<T>(self, body: T) -> Result<Response<T>, String> {
            Ok(Response {
                status: self.status,
                headers: self.headers,
                body,
            })
        }
    }
}
