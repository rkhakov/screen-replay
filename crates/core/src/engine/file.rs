//! The output file of the current recording.
use super::pipeline::Pipeline;
use crate::fmp4::Fmp4Writer;
use crate::h264::EncodedSample;
use crate::naming::{file_name, unique_path};
use crate::platform::{FileSink, OutputFile};
use std::io;
use std::path::{Path, PathBuf};

/// Media timescale of written files.
const TIMESCALE: u32 = 90_000;

type FileWriter = Fmp4Writer<Box<dyn OutputFile>>;

/// Output file of the current recording. Opened lazily once the encoder config is known.
pub(super) enum FileSlot {
    Idle,
    Wanted {
        preset: String,
        started: chrono::NaiveDateTime,
    },
    Open {
        path: PathBuf,
        writer: FileWriter,
    },
}

impl FileSlot {
    pub(super) fn is_active(&self) -> bool {
        !matches!(self, FileSlot::Idle)
    }

    /// A writer exists (at least the init segment was written).
    pub(super) fn is_open(&self) -> bool {
        matches!(self, FileSlot::Open { .. })
    }

    /// Writes one live sample, opening the file first (with the ring buffer
    /// `snapshot`) when it is wanted and the config is available. On error the
    /// slot is reset to `Idle` (the writer is never reused).
    pub(super) fn write(
        &mut self,
        s: &EncodedSample,
        pipeline: &Pipeline,
        files: &dyn FileSink,
        dir: &Path,
    ) -> io::Result<()> {
        let res = self.write_inner(s, pipeline, files, dir);
        if res.is_err() {
            *self = FileSlot::Idle;
        }
        res
    }

    fn write_inner(
        &mut self,
        s: &EncodedSample,
        pipeline: &Pipeline,
        files: &dyn FileSink,
        dir: &Path,
    ) -> io::Result<()> {
        if let FileSlot::Wanted { preset, started } = self {
            let Some(cfg) = pipeline.config() else {
                return Ok(());
            };
            let path = unique_path(dir, &file_name(preset, *started));
            let mut writer = Fmp4Writer::new(files.create(&path)?, &cfg, TIMESCALE)?;
            for old in pipeline.ring.snapshot() {
                writer.write_sample(&old)?;
            }
            writer.get_mut().sync()?;
            *self = FileSlot::Open { path, writer };
        }
        match self {
            FileSlot::Open { writer, .. } => {
                let before = writer.fragments();
                writer.write_sample(s)?;
                if writer.fragments() != before {
                    writer.get_mut().sync()?; // a finished GOP survives a crash
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Closes the file. `None` if nothing was written yet.
    pub(super) fn end(&mut self) -> Option<io::Result<PathBuf>> {
        match std::mem::replace(self, FileSlot::Idle) {
            FileSlot::Open { path, writer } => {
                Some(writer.finish().and_then(|mut f| f.sync()).map(|_| path))
            }
            _ => None,
        }
    }
}
