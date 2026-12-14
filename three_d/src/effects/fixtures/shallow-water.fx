{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "水面波纹",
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
        "id": "water", "name": "FluidSystem", "enabled": true,
        "kind": {
          "type": "fluid_system",
          "definition": {
            "anchor": "root",
            "preset": "ripples",
            "resolution": 128,
            "initial_depth": 0.6,
            "inflow": 0,
            "outflow": 0,
            "force": [0, 0],
            "damping": 0.12,
            "baffle_enabled": false,
            "baffle_center": [0, 0],
            "baffle_size": [0.8, 4],
            "pulse_interval_ticks": 240,
            "prewarm_steps": 0
          }
        }
      }]
    }
  }
}
