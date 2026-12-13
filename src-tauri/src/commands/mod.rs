//! Points d'entrée IPC. Chaque commande valide ses entrées puis délègue au service concerné.

pub mod downloads;
pub mod engine;
pub mod library;
pub mod personalize;
pub mod settings;
pub mod updater;

use serde::Serialize;

use crate::database::DbError;
use crate::wallpaper::EngineError;

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("{0}")]
    Invalid(String),
    #[error("élément introuvable dans la bibliothèque")]
    NotFound,
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl Serialize for CommandError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type CmdResult<T> = Result<T, CommandError>;
