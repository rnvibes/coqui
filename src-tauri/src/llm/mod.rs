//! Local GGUF chat powered by `teke` (`llama.cpp`), backed by `vnd.coqui-llm` notes.
//!
//! - `settings`: what a chat note says it is set to.
//! - `chat_note`: the chat note itself, made from the template, and its text of questions, answers and what came between.
//! - `expand`: what the model is given of a post, and what of the vault it may see.
//! - `tools`: the vault's tools, and the question asked before one does what it may not alone.
//! - `turn`: one turn, from the note to the model and back, and how it is stopped.
//! - `title`: a chat titled by its model.
//! - `write_on`: a note written on at the cursor, a sentence at a time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use teke::prompts::PromptCatalog;
use teke::tool::{ToolEffect, ToolOutcome, ToolSpec};
use teke::sampler::SamplerOverrides;
use teke::{Config, Message, SessionParams};
use teke_chat::{Chat, ChatEvent, FinishReason, TurnControl, TurnRequest};

use rana::markup::transclude::{transclusion, Transclusion};

use crate::markup::Vault;
use crate::note::{find_note_id, load_note, write_note, ConnVault, FieldIn, NoteIn, NoteOut};

mod settings;
mod turn;
mod chat_note;
mod expand;
mod tools;
mod title;
mod write_on;

pub use settings::*;
pub use turn::*;
pub use chat_note::*;
pub use expand::*;
pub use tools::*;
pub use title::*;
pub use write_on::*;
