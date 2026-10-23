//! Disk-backed report history. Only the current Value and fixed I/O buffers are resident.
//! This is an observer change: it does not trim or alter font workload owners.
use super::{ProbeResult, emit, new_output};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const COPY_BUFFER_BYTES: usize = 8192;

pub struct StageReport {
    directory: PathBuf,
    stages: Option<File>,
    geometry: Option<File>,
    stage_count: usize,
    has_geometry: bool,
}

impl StageReport {
    pub fn new() -> ProbeResult<Self> {
        let report = Self::in_directory(&std::env::temp_dir())?;
        eprintln!(
            "font_memory_probe: report spool {}",
            report.directory.display()
        );
        Ok(report)
    }

    fn in_directory(root: &Path) -> ProbeResult<Self> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("report temporary directory {}: {e}", root.display()))?;
        let directory = root.join(format!("font-memory-probe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory)
            .map_err(|e| format!("report spool {}: {e}", directory.display()))?;
        // Install the cleanup guard before opening either file, including partial failures.
        let mut report = Self {
            directory,
            stages: None,
            geometry: None,
            stage_count: 0,
            has_geometry: false,
        };
        report.stages = Some(report.new_spool("stages.json")?);
        report.geometry = Some(report.new_spool("geometry.json")?);
        Ok(report)
    }

    fn new_spool(&self, name: &str) -> ProbeResult<File> {
        OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(self.directory.join(name))
            .map_err(|e| format!("report {name} spool: {e}"))
    }

    /// Own and release each stage after the spool and optional JSONL event are flushed.
    /// atlas_create/repeat stay report-only, matching the original stdout event protocol.
    pub fn stage(&mut self, value: Value, stdout: bool) -> ProbeResult<()> {
        let mut out = BufWriter::with_capacity(COPY_BUFFER_BYTES, self.stages.as_mut().unwrap());
        if self.stage_count != 0 {
            out.write_all(b",").map_err(|e| e.to_string())?;
        }
        serde_json::to_writer(&mut out, &value).map_err(|e| format!("stage spool: {e}"))?;
        out.flush().map_err(|e| format!("stage spool flush: {e}"))?;
        self.stage_count += 1;
        if stdout {
            emit(&value)?;
        }
        Ok(())
    }

    pub fn geometry(&mut self, value: Value) -> ProbeResult<()> {
        if self.has_geometry {
            return Err("report geometry already recorded".into());
        }
        let mut out = BufWriter::with_capacity(COPY_BUFFER_BYTES, self.geometry.as_mut().unwrap());
        serde_json::to_writer(&mut out, &value).map_err(|e| format!("geometry spool: {e}"))?;
        out.flush()
            .map_err(|e| format!("geometry spool flush: {e}"))?;
        self.has_geometry = true;
        Ok(())
    }

    /// metadata has null placeholders for the two spool-backed fields. No complete
    /// report Value, string, byte vector, or deserialized history is ever constructed.
    fn write_report(&mut self, out: &mut impl Write, metadata: &Value) -> ProbeResult<()> {
        let fields = metadata
            .as_object()
            .ok_or("report metadata must be an object")?;
        if fields.get("stages") != Some(&Value::Null)
            || fields.get("geometry") != Some(&Value::Null)
        {
            return Err("report metadata requires null stages/geometry placeholders".into());
        }
        out.write_all(b"{").map_err(|e| e.to_string())?;
        for (index, (key, value)) in fields.iter().enumerate() {
            if index != 0 {
                out.write_all(b",").map_err(|e| e.to_string())?;
            }
            serde_json::to_writer(&mut *out, key).map_err(|e| e.to_string())?;
            out.write_all(b":").map_err(|e| e.to_string())?;
            match key.as_str() {
                "stages" => {
                    out.write_all(b"[").map_err(|e| e.to_string())?;
                    copy_spool(self.stages.as_mut().unwrap(), out)?;
                    out.write_all(b"]").map_err(|e| e.to_string())?;
                }
                "geometry" if self.has_geometry => {
                    copy_spool(self.geometry.as_mut().unwrap(), out)?;
                }
                _ => serde_json::to_writer(&mut *out, value).map_err(|e| e.to_string())?,
            }
        }
        out.write_all(b"}").map_err(|e| e.to_string())
    }

    fn write_stdout_report(&mut self, out: &mut impl Write, metadata: &Value) -> ProbeResult<()> {
        out.write_all(b"{\"event\":\"REPORT\",\"report\":")
            .map_err(|e| e.to_string())?;
        self.write_report(out, metadata)?;
        out.write_all(b"}\n").map_err(|e| e.to_string())
    }

    pub fn finish(mut self, metadata: Value, output: Option<&Path>) -> ProbeResult<()> {
        let result = if let Some(path) = output {
            // create_new preserves existing baselines and rejects symlink/hardlink paths.
            let mut out = BufWriter::with_capacity(COPY_BUFFER_BYTES, new_output(path)?);
            self.write_report(&mut out, &metadata)
                .and_then(|_| out.write_all(b"\n").map_err(|e| e.to_string()))
                .and_then(|_| out.flush().map_err(|e| e.to_string()))
        } else {
            let stdout = io::stdout();
            let mut out = BufWriter::with_capacity(COPY_BUFFER_BYTES, stdout.lock());
            self.write_stdout_report(&mut out, &metadata)
                .and_then(|_| out.flush().map_err(|e| e.to_string()))
        };
        // Close files before directory removal, also on systems disallowing unlink-open.
        let cleanup = self.cleanup();
        match (result, cleanup) {
            (Err(error), Err(cleanup)) => Err(format!("{error}; {cleanup}")),
            (Err(error), _) | (_, Err(error)) => Err(error),
            _ => Ok(()),
        }
    }

    fn cleanup(&mut self) -> ProbeResult<()> {
        self.stages.take();
        self.geometry.take();
        match std::fs::remove_dir_all(&self.directory) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!(
                "report spool cleanup {}: {e}",
                self.directory.display()
            )),
        }
    }
}

impl Drop for StageReport {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            // Error paths still report cleanup failures without replacing the workload error.
            eprintln!("font_memory_probe: {error}");
        }
    }
}

fn copy_spool(file: &mut File, out: &mut impl Write) -> ProbeResult<()> {
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("report spool seek: {e}"))?;
    let mut buffer = [0; COPY_BUFFER_BYTES];
    loop {
        let len = file
            .read(&mut buffer)
            .map_err(|e| format!("report spool read: {e}"))?;
        if len == 0 {
            return Ok(());
        }
        out.write_all(&buffer[..len])
            .map_err(|e| format!("report output: {e}"))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spool() -> StageReport {
        StageReport::in_directory(&std::env::temp_dir()).unwrap()
    }

    fn metadata() -> Value {
        json!({"schema_version":1,"config":{"cycles":20,"atlases":4,"repeat":1000},
            "stages":null,"geometry":null,"backend":"test","pid":12,
            "post_workload_fallback_diagnostics":[{"character":"中","font_id":4}],
            "process_elapsed_before_report_us":123,"limitations":["same schema"]})
    }

    #[test]
    fn complete_report_and_stdout_envelope_preserve_every_field_and_stage_order() {
        let mut report = spool();
        let mut expected = metadata();
        let stages = vec![
            json!({"stage":"directory","stats":{"parsed_faces_retired":true}}),
            json!({"stage":"atlas_create","cycle":0,"owner":0,"stats":{"backend_cache":{"rasterizations":12}}}),
            json!({"stage":"cycle_drop","cycle":0,"stats":{"backend_residency":{"leased_faces":0}}}),
        ];
        for stage in &stages {
            report.stage(stage.clone(), false).unwrap();
        }
        let geometry = json!({"text":"中é","lines":[{"baseline":1.25,"boundaries":[{"byte":3,"x":0.5}]}],
            "glyph_quads":[{"rect":{"min":[0,1],"max":[4,8]},"uv_min":[0.1,0.2]}]});
        report.geometry(geometry.clone()).unwrap();
        expected["stages"] = json!(stages);
        expected["geometry"] = geometry;
        let mut bytes = Vec::new();
        report.write_report(&mut bytes, &metadata()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
        bytes.clear();
        report.write_stdout_report(&mut bytes, &metadata()).unwrap();
        assert_eq!(bytes.last(), Some(&b'\n'));
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            json!({"event":"REPORT","report":expected})
        );
        let path = report.directory.clone();
        let output = path.with_extension("complete.json");
        report.finish(metadata(), Some(&output)).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&std::fs::read(&output).unwrap()).unwrap(),
            expected
        );
        std::fs::remove_file(output).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn existing_output_is_preserved_and_spools_are_removed() {
        let report = spool();
        let path = report.directory.clone();
        let output = path
            .parent()
            .unwrap()
            .join(format!("existing-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&output, b"frozen baseline").unwrap();
        assert!(
            report
                .finish(metadata(), Some(&output))
                .unwrap_err()
                .contains("new output")
        );
        assert_eq!(std::fs::read(&output).unwrap(), b"frozen baseline");
        assert!(!path.exists());
        std::fs::remove_file(output).unwrap();
    }

    #[test]
    fn write_failure_and_workload_early_return_remove_spools() {
        struct Fails;
        impl Write for Fails {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("injected sink failure"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut report = spool();
        report.stage(json!({"stage":"cycle_drop"}), false).unwrap();
        let path = report.directory.clone();
        assert!(
            report
                .write_report(&mut Fails, &metadata())
                .unwrap_err()
                .contains("injected sink failure")
        );
        drop(report);
        assert!(!path.exists());
        let report = spool();
        let path = report.directory.clone();
        let missing = path.join("no-parent/report.json");
        assert!(report.finish(metadata(), Some(&missing)).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn stage_and_geometry_spool_failures_are_returned_and_cleaned_up() {
        let mut report = spool();
        let path = report.directory.clone();
        // A read-only handle deterministically rejects writes even when tests run as root.
        report.stages = Some(File::open(path.join("stages.json")).unwrap());
        assert!(report.stage(json!({"stage":"directory"}), false).is_err());
        assert_eq!(report.stage_count, 0);
        report.geometry = Some(File::open(path.join("geometry.json")).unwrap());
        assert!(report.geometry(json!({"text":"geometry"})).is_err());
        assert!(!report.has_geometry);
        drop(report);
        assert!(!path.exists());
    }

    #[test]
    fn maximum_stage_history_is_spooled_and_replayed_in_fixed_size_chunks() {
        struct CountChunks {
            bytes: usize,
            largest: usize,
        }
        impl Write for CountChunks {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.bytes += bytes.len();
                self.largest = self.largest.max(bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut report = spool();
        let path = report.directory.clone();
        // Max cycles * max atlases * four owner stages, plus directory/drop stages.
        let count = 1 + 20 * (4 * 4 + 1);
        for stage in 0..count {
            report.stage(json!({"stage":stage,"durations_us":vec![123456789_u64;1000],"stats":{"owner":stage}}), false).unwrap();
        }
        let spool_bytes = report.stages.as_ref().unwrap().metadata().unwrap().len() as usize;
        assert!(spool_bytes > 3_000_000);
        assert_eq!(report.stage_count, count);
        // Verify all history is replayed through bounded chunks.
        let mut sink = CountChunks {
            bytes: 0,
            largest: 0,
        };
        report.write_report(&mut sink, &metadata()).unwrap();
        assert!(sink.bytes > spool_bytes);
        assert!(sink.largest <= COPY_BUFFER_BYTES);
        // Destroy disk history: replay must read it rather than retain Values.
        report.stages.as_mut().unwrap().set_len(0).unwrap();
        let mut bytes = Vec::new();
        report.write_report(&mut bytes, &metadata()).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["stages"], json!([]));
        assert_eq!(value["geometry"], Value::Null);
        drop(report);
        assert!(!path.exists());
    }
}
