{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "营火",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 960,
      "play_mode": "periodic",
      "seed": 1,
      "resources": [],
      "anchors": [
        {
          "id": "root",
          "preview_transform": {
            "translation": [0, 0, 0],
            "rotation": [0, 0, 0, 1],
            "scale": [1, 1, 1]
          }
        }
      ],
      "paths": [],
      "emitters": [],
      "surfaces": [],
      "fire": {
        "grid": { "voxel_size": 0.08, "max_voxels": 262144 },
        "emitter": {
          "shape": "disk",
          "position": [0, 0.27, 0],
          "radius": 0.8,
          "flame": 1,
          "heat": 10,
          "smoke": 0
        },
        "buoyancy": 4.7,
        "flame_brightness": 0.9
      }
    }
  }
}
