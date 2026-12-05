use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gpui::{Context, Task, Window};
use muxy_app_core::browser::api::{Request, encode_reply};
use muxy_protocol::transport::{LocalListener, LocalStream};
use serde_json::Value;

use crate::model::AppModel;

const CONCURRENT: usize = 16;

pub(crate) struct Incoming {
    pub request: Request,
    reply: async_channel::Sender<Result<Value, String>>,
}

impl Incoming {
    pub(crate) fn reply(self, result: Result<Value, String>) {
        let _ = self.reply.try_send(result);
    }
}

#[derive(Debug)]
pub(crate) struct AppSocket {
    path: PathBuf,
}

impl Drop for AppSocket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) fn listen(path: &Path) -> io::Result<(AppSocket, async_channel::Receiver<Incoming>)> {
    if LocalStream::connect(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another Gambeterm app answers muxy commands",
        ));
    }
    let _ = std::fs::remove_file(path);
    let listener = LocalListener::bind(path)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let (requests, incoming) = async_channel::bounded(64);
    let busy = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("muxy-app-socket".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if requests.is_closed() {
                    break;
                }
                let requests = requests.clone();
                let busy = Arc::clone(&busy);
                while busy.load(Ordering::Acquire) >= CONCURRENT {
                    std::thread::sleep(Duration::from_millis(20));
                }
                busy.fetch_add(1, Ordering::AcqRel);
                let spawned = std::thread::Builder::new()
                    .name("muxy-app-request".into())
                    .spawn({
                        let busy = Arc::clone(&busy);
                        move || {
                            let _ = answer(stream, &requests);
                            busy.fetch_sub(1, Ordering::AcqRel);
                        }
                    });
                if spawned.is_err() {
                    busy.fetch_sub(1, Ordering::AcqRel);
                }
            }
        })?;
    Ok((
        AppSocket {
            path: path.to_owned(),
        },
        incoming,
    ))
}

fn answer(mut stream: LocalStream, requests: &async_channel::Sender<Incoming>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let result = match Request::read(&stream) {
        Ok(request) => {
            let (reply, replied) = async_channel::bounded(1);
            if requests.send_blocking(Incoming { request, reply }).is_err() {
                Err("Gambeterm is closing".to_owned())
            } else {
                replied
                    .recv_blocking()
                    .unwrap_or_else(|_| Err("Gambeterm is closing".to_owned()))
            }
        }
        Err(error) => Err(format!("invalid request: {error}")),
    };
    stream.write_all(&encode_reply(&result))?;
    stream.flush()
}

impl AppModel {
    pub(crate) fn start_app_socket(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = muxy_app_core::browser::api::socket_path(
            self.path.parent().unwrap_or_else(|| Path::new(".")),
        );
        let (socket, requests) = match listen(&path) {
            Ok(listening) => listening,
            Err(error) => {
                crate::diagnostics::event("app.socket", format_args!("error={error}"));
                return;
            }
        };
        self.app_socket = Some(socket);
        cx.spawn_in(window, async move |model, cx| {
            while let Ok(incoming) = requests.recv().await {
                let verb = incoming.request.verb.clone();
                let shows_session = verb == "session.show";
                let reloads_settings = verb == "settings.reload";
                let manages_extension = verb.starts_with("extension.");
                let manages_layout = matches!(verb.as_str(), "layout.save" | "layout.apply");
                if !shows_session && !reloads_settings && !manages_extension && !manages_layout {
                    incoming.reply(Err(format!("unknown command {verb}")));
                    continue;
                }
                let args = incoming.request.args.clone();
                let Ok(reply) = model.update_in(cx, |model, window, cx| {
                    if shows_session {
                        Task::ready(model.show_session(&args, cx))
                    } else if reloads_settings {
                        Task::ready(
                            model
                                .reload_settings(cx)
                                .map(|()| serde_json::json!({ "reloaded": true })),
                        )
                    } else if manages_layout {
                        model.layout_cli_call(&verb, &args, cx)
                    } else if crate::model::extensions::is_page_verb(&verb) {
                        model.extension_page_cli_call(&verb, &args, window, cx)
                    } else {
                        model.extension_cli_call(&verb, &args, cx)
                    }
                }) else {
                    incoming.reply(Err("Gambeterm is closing".into()));
                    break;
                };
                cx.foreground_executor()
                    .spawn(async move { incoming.reply(reply.await) })
                    .detach();
            }
        })
        .detach();
    }
}
