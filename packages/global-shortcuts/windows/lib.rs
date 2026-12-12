//! @exact/global-shortcuts on Windows (LLP 1133.025 D3): a chord registered
//! system-wide while something reads it, through the host's one hot-key
//! table (`exact_painted::desktop`, `RegisterHotKey`), which raises
//! `globalshortcut` as a person's activation when it is pressed, once per
//! press unless `windows.repeat` asks for a press per keyboard repeat (LLP
//! 1133.025 D8). Under the agent the runner's substitute answers, unless the
//! drive binds it. While a session reads bare `PrintScreen`, which Snipping
//! Tool's setting reserves, the host asks its readings again when that
//! setting changes (#503).

use exact_painted::desktop::HotkeyEvent;
use exact_painted::package::{json, Context, Json, Package, Reply};

pub struct GlobalShortcuts {
    context: Context,
    /// The chords this session reads: `(id, keys)`.
    reading: Vec<(String, String)>,
    /// Whether the host asks this session's readings again when Print
    /// Screen is taken or given back.
    watching: bool,
    /// Active `globalPointer` observation state and registration number
    /// (LLP 1133.025 D3a).
    pointer_listening: bool,
    pointer_registration: Option<u64>,
}

impl GlobalShortcuts {
    fn answer(keys: &str, outcome: Result<(), &str>) -> Json {
        match outcome {
            Ok(()) => json!({ "keys": keys, "registered": true, "reason": null }),
            Err(reason) => json!({ "keys": keys, "registered": false, "reason": reason }),
        }
    }
}

impl Package for GlobalShortcuts {
    fn new(context: Context) -> Self {
        GlobalShortcuts {
            context,
            reading: Vec::new(),
            watching: false,
            pointer_listening: false,
            pointer_registration: None,
        }
    }

    fn later(&mut self, name: &str, args: &Json, _preferred: Option<&Json>, reply: Reply) {
        let Some(host) = self.context.desktop() else {
            return reply.error("NotSupportedError", None);
        };
        let keys = args["keys"].as_str().unwrap_or_default();
        match name {
            "globalShortcut" => {
                let id = args["id"].as_str().unwrap_or_default();
                let (session, extension) =
                    (self.context.session().to_owned(), self.context.extension());
                let repeat = args["windows"]["repeat"] == true;
                if keys == "PrintScreen" && !self.watching {
                    let (notifier, topic) =
                        (self.context.notifier(), format!("{extension}.{name}"));
                    host.watch_reserved(&session, Box::new(move || notifier.changed(&topic)));
                    self.watching = true;
                }
                // A press names the registration this read installed it for.
                let raises = HotkeyEvent {
                    extension,
                    event: "globalshortcut",
                    registration: self.context.registration(),
                };
                let outcome = host.register_hotkey(&session, id, keys, repeat, raises);
                let reading = (id.to_owned(), keys.to_owned());
                if outcome.is_err() {
                    // Asked again after the system took the chord, the host
                    // has dropped this reader.
                    self.reading.retain(|r| r != &reading);
                } else if !self.reading.contains(&reading) {
                    self.reading.push(reading);
                }
                let registered = match outcome {
                    Ok(()) => "registered".to_owned(),
                    Err(reason) => format!("not registered ({reason})"),
                };
                self.context.log(format!("{keys} for {id}: {registered}"));
                let mut answer = Self::answer(keys, outcome);
                answer["id"] = json!(id);
                reply.send(answer);
            }
            "checkGlobalShortcut" => reply.send(Self::answer(keys, host.check_hotkey(keys))),
            "globalShortcutStatus" => {
                reply.send(json!({ "available": true, "releaseEvents": false }))
            }
            "globalPointer" => {
                let registration = self.context.registration();
                if let (Some(reg), Some(current)) = (registration, self.pointer_registration) {
                    if reg < current {
                        return reply.error("AbortError", Some("stale registration"));
                    }
                    if reg == current && self.pointer_listening {
                        return reply.send(json!({ "listening": true }));
                    }
                }
                let notifier = self.context.notifier();
                let listening = host.start_global_pointer(
                    self.context.session(),
                    Box::new(move |edge| {
                        let event = if edge.down {
                            "globalpointerdown"
                        } else {
                            "globalpointerup"
                        };
                        let detail = json!({
                            "screenX": edge.screen_x,
                            "screenY": edge.screen_y,
                            "button": edge.button,
                            "altKey": edge.alt_key,
                            "ctrlKey": edge.ctrl_key,
                            "metaKey": edge.meta_key,
                            "shiftKey": edge.shift_key,
                            "timeStamp": edge.time_stamp,
                        });
                        match registration {
                            Some(reg) => notifier.emit_for(reg, event, json!([detail])),
                            None => notifier.emit(event, json!([detail])),
                        }
                    }),
                );
                self.pointer_listening = listening;
                self.pointer_registration = listening.then_some(registration).flatten();
                self.context.log(format!(
                    "globalPointer: {}",
                    if listening {
                        "listening"
                    } else {
                        "unavailable"
                    }
                ));
                reply.send(json!({ "listening": listening }));
            }
            _ => reply.error("NotSupportedError", None),
        }
    }

    fn call(&mut self, name: &str, _args: &Json) -> Json {
        match (name, self.context.desktop()) {
            ("globalShortcutStatusSync", Some(_)) => {
                json!({ "available": true, "releaseEvents": false })
            }
            _ => json!({ "error": "NotSupportedError" }),
        }
    }

    fn release(&mut self, name: &str, args: Option<&Json>) {
        if name == "globalPointer" {
            let registration = self.context.registration();
            if args.is_some()
                && registration.is_some()
                && self.pointer_registration.is_some()
                && registration != self.pointer_registration
            {
                return;
            }
            if self.pointer_listening {
                if let Some(host) = self.context.desktop() {
                    host.stop_global_pointer(self.context.session());
                }
                self.pointer_listening = false;
                self.context.log("globalPointer: released");
            }
            self.pointer_registration = None;
            return;
        }
        let Some(host) = self.context.desktop().filter(|_| name == "globalShortcut") else {
            return;
        };
        let session = self.context.session().to_owned();
        self.reading.retain(|(id, keys)| {
            let gone = args.is_none_or(|a| a["id"] == id.as_str() && a["keys"] == keys.as_str());
            if gone {
                host.unregister_hotkey(&session, id, keys);
            }
            !gone
        });
    }

    fn destroy(&mut self) {
        self.release("globalPointer", None);
        self.release("globalShortcut", None);
        if let Some(host) = self.context.desktop().filter(|_| self.watching) {
            host.unwatch_reserved(self.context.session());
        }
    }
}
