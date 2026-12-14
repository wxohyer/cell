{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "袅袅上升烟雾 (Rising Smoke)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 480,
      "play_mode": "periodic",
      "seed": 404,
      "resources": [
        {
          "id": "smoke_puff",
          "kind": "texture",
          "source": { "builtin": "smoke_puff" }
        }
      ],
      "anchors": [
        {
          "id": "chimney",
          "preview_transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0]
          }
        }
      ],
      "paths": [],
      "systems": [{
        "id": "particles", "name": "ParticleSystem", "enabled": true,
        "kind": { "type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "smoke_plume",
              "anchor": "chimney",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 480],
              "rate_per_second": 24,
              "bursts": [],
              "lifetime_ticks": [240, 336],
              "motion": {
                "kind": "ballistic",
                "speed": [0.22, 0.45],
                "cone_degrees": 24.0,
                "acceleration": [0.12, 0.28, 0.04]
              },
              "output": {
                "texture": "smoke_puff",
                "blend": "alpha",
                "intensity": 0.95
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.10 },
                { "u": 0.35, "value": 0.26 },
                { "u": 0.75, "value": 0.46 },
                { "u": 1.0, "value": 0.62 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.68, 0.70, 0.74, 0.0] },
                { "u": 0.18, "value": [0.74, 0.76, 0.80, 0.36] },
                { "u": 0.65, "value": [0.82, 0.84, 0.88, 0.22] },
                { "u": 1.0, "value": [0.88, 0.90, 0.92, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：Alpha 透明混合、低初速 + 向上浮力与横向微风加速度、size_over_life 随寿命平滑扩散以及柔和淡入淡出。",
        "baked": false
      }
    }
  }
}
