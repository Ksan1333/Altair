//! Tauri の代わりの薄い型（Deneb のコマンドを、Altair の内蔵サーバーの中でほぼそのまま動かすため）。
//! Deneb の `src-tauri/src/lib.rs` が使っていたものだけを、同じ名前・同じ使い方で用意する。
//! - `State`：管理している値への参照（`Arc` で持つ）
//! - `AppHandle`：管理している値・画面への知らせ（`emit`）・場所（`path`）
//! - `ipc::Channel`：コマンドから画面へ流す知らせ。内蔵サーバーの応答（1 行に 1 つの JSON）に流す
//!
//! 窓の操作（アイコン・明るさ・タイトルバーの色）は Altair の窓が持つので、ここにはない。

use serde::Serialize;
use serde_json::Value;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc};

/// 管理している値（Tauri の `State` と同じく、参照として使う）
pub struct State<'a, T: Send + Sync + 'static>(Arc<T>, PhantomData<&'a ()>);

impl<T: Send + Sync + 'static> State<'_, T> {
    pub fn from_arc(v: Arc<T>) -> Self {
        State(v, PhantomData)
    }
    pub fn arc(&self) -> Arc<T> {
        self.0.clone()
    }
}

impl<T: Send + Sync + 'static> std::ops::Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// 画面への知らせ（名前・中身）
#[derive(Debug, Clone)]
pub struct Emitted {
    pub event: String,
    pub payload: Value,
}

struct Inner {
    states: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    events: broadcast::Sender<Emitted>,
    home: Option<PathBuf>,
    version: String,
}

/// アプリ（Tauri の `AppHandle` の代わり）
#[derive(Clone)]
pub struct AppHandle(Arc<Inner>);

pub struct PackageInfo {
    pub version: String,
}

pub struct PathResolver(Option<PathBuf>);

impl PathResolver {
    pub fn home_dir(&self) -> Result<PathBuf, String> {
        self.0
            .clone()
            .ok_or_else(|| "ホームのフォルダーが分かりません".to_string())
    }
    /// `%APPDATA%`（前の Iori の置き場を探すのに使う）
    pub fn data_dir(&self) -> Result<PathBuf, String> {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| self.0.clone().map(|h| h.join("AppData").join("Roaming")))
            .ok_or_else(|| "APPDATA が分かりません".to_string())
    }
}

impl AppHandle {
    pub fn new(home: Option<PathBuf>, version: &str) -> Self {
        let (events, _) = broadcast::channel(256);
        AppHandle(Arc::new(Inner {
            states: Mutex::new(HashMap::new()),
            events,
            home,
            version: version.to_string(),
        }))
    }

    pub fn manage<T: Send + Sync + 'static>(&self, v: T) {
        self.0
            .states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(TypeId::of::<T>(), Arc::new(v));
    }

    pub fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'static, T>> {
        let any = self
            .0
            .states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&TypeId::of::<T>())
            .cloned()?;
        any.downcast::<T>().ok().map(State::from_arc)
    }

    /// 管理していない値を求めたら止まる（Tauri と同じ。起動の処理で必ず入れる）
    pub fn state<T: Send + Sync + 'static>(&self) -> State<'static, T> {
        self.try_state::<T>()
            .expect("Deneb の状態が用意されていません")
    }

    pub fn emit<S: Serialize>(&self, event: &str, payload: S) -> Result<(), String> {
        let payload = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        let _ = self.0.events.send(Emitted {
            event: event.to_string(),
            payload,
        });
        Ok(())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Emitted> {
        self.0.events.subscribe()
    }

    pub fn path(&self) -> PathResolver {
        PathResolver(self.0.home.clone())
    }

    pub fn package_info(&self) -> PackageInfo {
        PackageInfo {
            version: self.0.version.clone(),
        }
    }

    /// Altair の中では Deneb だけを閉じることはしない（画面は Altair へ戻る）
    pub fn exit(&self, _code: i32) {}
}

/// Tauri の `Manager`・`Emitter`（`use` を残すためだけ）
pub trait Manager {}
pub trait Emitter {}

pub mod ipc {
    use super::*;

    /// コマンドから画面へ流す知らせ。タグ（画面の引数の名前）をつけて、応答の行に流す
    pub struct Channel<T> {
        tag: String,
        tx: mpsc::UnboundedSender<Value>,
        _t: PhantomData<fn(T)>,
    }

    impl<T> Clone for Channel<T> {
        fn clone(&self) -> Self {
            Channel {
                tag: self.tag.clone(),
                tx: self.tx.clone(),
                _t: PhantomData,
            }
        }
    }

    impl<T: Serialize> Channel<T> {
        pub fn new(tag: &str, tx: mpsc::UnboundedSender<Value>) -> Self {
            Channel {
                tag: tag.to_string(),
                tx,
                _t: PhantomData,
            }
        }
        pub fn send(&self, data: T) -> Result<(), String> {
            let data = serde_json::to_value(data).map_err(|e| e.to_string())?;
            self.tx
                .send(serde_json::json!({ "ch": self.tag, "data": data }))
                .map_err(|_| "画面とのつながりが切れました".to_string())
        }
    }

    /// バイト列の応答（画面へは Base64 で返す）
    pub struct Response(pub Vec<u8>);

    impl Response {
        pub fn new(v: Vec<u8>) -> Self {
            Response(v)
        }
    }
}

pub mod async_runtime {
    pub use tokio::spawn;
    pub use tokio::task::spawn_blocking;
    pub type Mutex<T> = tokio::sync::Mutex<T>;
}
