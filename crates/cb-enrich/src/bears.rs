//! Which notes bear on a question. The model is asked once about all of them, and nothing about them leaves the PC, so
//! private notes are asked about like the others.

use cb_llm::LlmError;
use cb_types::{EntryId, JobOwner, Priority};

use crate::enricher::{Enricher, ask};

impl Enricher {
    /// How strongly each of `notes` bears on `question`, in their order; 0 is not at all. `None` while notes wait anyway,
    /// because the person said so or the PC is busy with something else: this was not asked for, so it waits too.
    pub async fn what_bears(
        &self,
        id: EntryId,
        question: &str,
        notes: &[String],
    ) -> Result<Option<Vec<u8>>, LlmError> {
        if notes.is_empty() {
            return Ok(Some(Vec::new()));
        }
        if self.inner.is_held() {
            return Ok(None);
        }
        let req = cb_prompts::bears::build(question, notes);
        let v = ask::<cb_prompts::bears::Out>(&self.inner, req, Priority::UserVisible, JobOwner::Entry(id)).await?;
        Ok(Some(v.value.strengths()))
    }
}
