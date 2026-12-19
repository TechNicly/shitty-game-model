//! The local model in the app. A thin wrapper so the app builds with the local model
//! (default feature `llm`) or without it (`--no-default-features`), with the same API.

#[cfg(feature = "llm")]
pub use real::Llm;
#[cfg(not(feature = "llm"))]
pub use stub::Llm;

#[cfg(feature = "llm")]
mod real {
    use gm_infer::{Status, Worker};
    use gm_model::Design;
    use std::time::Duration;

    /// The local model, loading and running on a background thread.
    pub struct Llm {
        worker: Worker,
    }

    impl Llm {
        /// Starts loading the model, if one is installed.
        pub fn start() -> Self {
            Self {
                worker: Worker::start(),
            }
        }

        /// Ready for a request right now.
        pub fn ready(&self) -> bool {
            matches!(self.worker.status(), Status::Ready(_)) && !self.worker.busy()
        }

        /// Loaded, whether or not it's busy.
        pub fn loaded(&self) -> bool {
            matches!(self.worker.status(), Status::Ready(_))
        }

        /// Still loading from disk.
        pub fn loading(&self) -> bool {
            matches!(self.worker.status(), Status::Loading)
        }

        /// Working on a request.
        pub fn busy(&self) -> bool {
            self.worker.busy()
        }

        /// Asks the model to read a description. False if it can't right now.
        pub fn submit(&mut self, text: &str) -> bool {
            self.worker.submit(text)
        }

        /// A finished reading, if any.
        pub fn poll(&mut self) -> Option<(Design, Duration)> {
            self.worker.poll()
        }

        /// One line saying who reads the descriptions.
        pub fn status_text(&self) -> String {
            match self.worker.status() {
                Status::Missing => {
                    "keyword model · no local model installed (run scripts\\get-model.ps1)".into()
                }
                Status::Loading => "keyword model · local model loading...".into(),
                Status::Ready(name) => format!("local model ({name}), on this PC, offline"),
                Status::Failed(e) => format!("keyword model · local model failed to load: {e}"),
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
        pub fn start() -> Self {
            Self
        }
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
        pub fn poll(&mut self) -> Option<(Design, Duration)> {
            None
        }
        pub fn status_text(&self) -> String {
            "keyword model (this build has no local model)".into()
        }
    }
}
