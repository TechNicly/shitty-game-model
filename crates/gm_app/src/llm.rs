//! The local model in the app. A thin wrapper so the app builds with the local model
//! (default feature `llm`) or without it (`--no-default-features`), with the same API.
//! The quality slider can switch it off (freeing its memory) and on again.

#[cfg(feature = "llm")]
pub use real::Llm;
#[cfg(not(feature = "llm"))]
pub use stub::Llm;

#[cfg(feature = "llm")]
mod real {
    use gm_infer::{Status, Worker};
    use gm_model::Design;
    use std::time::Duration;

    /// The local model, loading and running on a background thread, or switched off.
    pub struct Llm {
        worker: Option<Worker>,
    }

    impl Llm {
        /// Switched off: the keyword reader handles everything.
        pub fn off() -> Self {
            Self { worker: None }
        }

        /// Switches on (loads the model) or off (frees it).
        pub fn set_enabled(&mut self, on: bool) {
            match (on, self.worker.is_some()) {
                (true, false) => self.worker = Some(Worker::start()),
                (false, true) => self.worker = None,
                _ => {}
            }
        }

        fn status(&self) -> Option<&Status> {
            self.worker.as_ref().map(|w| w.status())
        }

        /// Ready for a request right now.
        pub fn ready(&self) -> bool {
            self.loaded() && !self.busy()
        }

        /// Loaded, whether or not it's busy.
        pub fn loaded(&self) -> bool {
            matches!(self.status(), Some(Status::Ready(_)))
        }

        /// Still loading from disk.
        pub fn loading(&self) -> bool {
            matches!(self.status(), Some(Status::Loading))
        }

        /// Working on a request.
        pub fn busy(&self) -> bool {
            self.worker.as_ref().is_some_and(|w| w.busy())
        }

        /// Asks the model to read a description. False if it can't right now.
        pub fn submit(&mut self, text: &str) -> bool {
            self.worker.as_mut().is_some_and(|w| w.submit(text))
        }

        /// Teaches the model that `text` should have meant `answer` (engine words).
        pub fn learn(&mut self, text: &str, answer: &str) -> bool {
            self.worker.as_mut().is_some_and(|w| w.learn(text, answer))
        }

        /// A finished reading, if any.
        pub fn poll(&mut self) -> Option<(Design, Duration)> {
            self.worker.as_mut().and_then(|w| w.poll())
        }

        /// One line saying who reads the descriptions.
        pub fn status_text(&self) -> String {
            match self.worker.as_ref() {
                None => "keyword model · local model off at this quality".into(),
                Some(w) => match w.status() {
                    Status::Missing => {
                        "keyword model · no local model installed (run scripts\\get-model.ps1)"
                            .into()
                    }
                    Status::Loading => "keyword model · local model loading...".into(),
                    Status::Ready(name) => {
                        let learned = w.learned_count();
                        let mut s = format!("local model ({name}), on this PC, offline");
                        if learned > 0 {
                            s.push_str(&format!(" · learned {learned} of your corrections"));
                        }
                        s
                    }
                    Status::Failed(e) => format!("keyword model · local model failed to load: {e}"),
                },
            }
        }
    }
}

#[cfg(not(feature = "llm"))]
mod stub {
    use gm_model::Design;
    use std::time::Duration;

    /// Built without the local model: everything goes to the keyword model.
    pub struct Llm;

    impl Llm {
        pub fn off() -> Self {
            Self
        }
        pub fn set_enabled(&mut self, _on: bool) {}
        pub fn ready(&self) -> bool {
            false
        }
        pub fn loaded(&self) -> bool {
            false
        }
        pub fn loading(&self) -> bool {
            false
        }
        pub fn busy(&self) -> bool {
            false
        }
        pub fn submit(&mut self, _text: &str) -> bool {
            false
        }
        pub fn learn(&mut self, _text: &str, _answer: &str) -> bool {
            false
        }
        pub fn poll(&mut self) -> Option<(Design, Duration)> {
            None
        }
        pub fn status_text(&self) -> String {
            "keyword model (this build has no local model)".into()
        }
    }
}
