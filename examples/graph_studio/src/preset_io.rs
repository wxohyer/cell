//! Unified `StudioPreset` JSON export/import helpers for `graph_studio`.
//!
//! Keeps serialization strictly domain-agnostic via `graph_canvas::StudioPreset`,
//! supporting in-memory roundtrips, status summaries, and desktop file persistence.

use graph_canvas::{
    GridStyleTokens, InteractionTokens, NodeStyleTokens, PerfToggleConfig, StudioPreset,
    WireQualityConfig, WireStyleTokens,
};

/// Result metadata returned after exporting or importing a [`StudioPreset`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetIoSummary {
    pub json: String,
    pub bytes: usize,
    pub message: String,
}

/// Captures live studio token state into a versioned [`StudioPreset`].
#[allow(clippy::too_many_arguments)]
pub fn snapshot_preset(
    name: impl Into<String>,
    dark_theme: bool,
    node_style: NodeStyleTokens,
    wire_style: WireStyleTokens,
    wire_quality: WireQualityConfig,
    grid_style: GridStyleTokens,
    interaction: InteractionTokens,
    perf: PerfToggleConfig,
) -> StudioPreset {
    StudioPreset {
        schema_version: graph_canvas::STUDIO_PRESET_SCHEMA_VERSION,
        name: name.into(),
        dark_theme,
        node_style,
        wire_style,
        wire_quality,
        grid_style,
        interaction,
        perf,
    }
}

/// Exports a [`StudioPreset`] to pretty JSON and optionally persists it to a desktop file path.
pub fn export_preset_json(preset: &StudioPreset) -> Result<PresetIoSummary, String> {
    let json = preset
        .to_json_pretty()
        .map_err(|e| format!("Preset serialize failed: {e}"))?;
    let bytes = json.len();

    #[cfg(not(target_arch = "wasm32"))]
    let path_note = {
        let path = default_preset_file_path();
        match std::fs::write(&path, &json) {
            Ok(()) => format!("Exported {bytes}B -> {}", path.display()),
            Err(err) => format!("Exported {bytes}B in memory (disk write skipped: {err})"),
        }
    };
    #[cfg(target_arch = "wasm32")]
    let path_note = format!("Exported {bytes}B JSON (in-memory buffer)");

    Ok(PresetIoSummary {
        json,
        bytes,
        message: path_note,
    })
}

/// Imports a [`StudioPreset`] from either an explicit JSON buffer or the default desktop file.
pub fn import_preset_json(fallback_json: Option<&str>) -> Result<(StudioPreset, String), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = default_preset_file_path();
        if let Ok(disk_json) = std::fs::read_to_string(&path)
            && !disk_json.trim().is_empty()
        {
            let preset = StudioPreset::from_json(&disk_json)
                .map_err(|e| format!("Invalid preset JSON at {}: {e}", path.display()))?;
            let msg = format!(
                "Imported {} ({}B) <- {}",
                preset.name,
                disk_json.len(),
                path.display()
            );
            return Ok((preset, msg));
        }
    }

    let Some(raw) = fallback_json.filter(|s| !s.trim().is_empty()) else {
        return Err("No exported preset JSON available yet — click Export first.".into());
    };
    let preset =
        StudioPreset::from_json(raw).map_err(|e| format!("Invalid preset JSON buffer: {e}"))?;
    let msg = format!("Imported {} from buffer ({}B)", preset.name, raw.len());
    Ok((preset, msg))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn default_preset_file_path() -> std::path::PathBuf {
    std::env::temp_dir().join("graph_studio_preset.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_export_and_import_roundtrip_restores_all_tokens() {
        let mut preset = StudioPreset::dark_default();
        preset.name = "Bench Roundtrip".into();
        preset.wire_style.orb_tail_length = 0.78;
        preset.wire_style.orb_speed_scale = 2.25;
        preset.grid_style = GridStyleTokens::dark_classic();
        preset.perf.early_z_enabled = false;
        preset.perf.adaptive_subdivision = false;
        preset.interaction.pin_field.repulsion_enabled = false;

        let exported = export_preset_json(&preset).expect("export must succeed");
        assert!(exported.bytes > 100);
        let (imported, msg) =
            import_preset_json(Some(&exported.json)).expect("import must succeed");
        assert_eq!(imported, preset);
        assert!(
            msg.contains("Bench Roundtrip"),
            "import message must include preset name, got: {msg}"
        );
    }
}
