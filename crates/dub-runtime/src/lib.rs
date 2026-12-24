//! # dub-runtime
//!
//! O que a CLI e o app de desktop têm em comum, acima do `dub-core`:
//!
//! - [`engines`] — monta o `EngineSet` tentando engine nativa e caindo para Python;
//! - [`job`] — executa uma dublagem de vídeo do início ao fim emitindo [`JobEvent`]s;
//! - [`project`] — personagens, vozes e falas de um vídeo, para revisar e redublar só o que mudou;
//! - [`doctor`] — diagnóstico de hardware, ferramentas, engines e modelos.

pub mod comparison;
pub mod doctor;
pub mod doubts;
pub mod engines;
pub mod job;
pub mod level_models;
pub mod project;
pub mod quality;
pub mod recommend;
pub mod scoring;
#[cfg(feature = "native")]
pub mod screen_subs;
pub mod storage;
pub mod tuning;
pub mod voices;
pub mod wave;

pub use doctor::{doctor, DoctorReport, ToolStatus};
pub use dub_media::Ffmpeg;
pub use engines::{build, default_stretcher, EngineChoice, Impl};
pub use job::{installed_voices, run_redub, run_video_job, JobEvent, JobRequest, JobResult, RedubRequest};
pub use level_models::models_for;
pub use project::{Character, CharacterSummary, Line, Project};
pub use quality::{recommend_quality, Quality, QualityPreset};
