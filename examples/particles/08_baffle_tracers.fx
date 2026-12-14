{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "挡板绕流与示踪",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 960,
      "play_mode": "periodic",
      "seed": 1,
      "resources": [],
      "anchors": [{
        "id": "root",
        "preview_transform": {
          "translation": [0, 0, 0],
          "rotation": [0, 0, 0, 1],
          "scale": [1, 1, 1]
        }
      }],
      "paths": [],
      "surfaces": [],
      "systems": [{
        "id": "water", "name": "浅水槽", "enabled": true,
        "kind": {
          "type": "fluid_system",
          "definition": {
            "anchor": "root",
            "preset": "baffle",
            "resolution": 128,
            "initial_depth": 0.4,
            "inflow": 1.2,
            "outflow": 1.2,
            "force": [0, 0],
            "damping": 0.12,
            "baffle_enabled": true,
            "baffle_center": [0, 0],
            "baffle_size": [0.8, 4],
            "pulse_interval_ticks": 180,
            "prewarm_steps": 30,
            "surface": {
              "color": [0.018, 0.35, 0.39],
              "absorption": [2.1, 0.5, 0.35],
              "roughness": 0.16,
              "opacity": 0.48,
              "refraction": 0.52
            },
            "tracer_count": 384,
            "feedback": false
          }
        }
      }]
    }
  }
}
