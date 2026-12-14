{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "飘落雪花 (Gentle Snowfall)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 480,
      "play_mode": "periodic",
      "seed": 505,
      "resources": [
        {
          "id": "soft_flake",
          "kind": "texture",
          "source": { "builtin": "soft_circle" }
        },
        {
          "id": "crisp_flake",
          "kind": "texture",
          "source": { "builtin": "hard_circle" }
        }
      ],
      "anchors": [
        {
          "id": "sky_canopy",
          "preview_transform": {
            "translation": [0.0, 2.2, 0.0],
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
              "id": "large_flakes",
              "anchor": "sky_canopy",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [1.0, 0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 480],
              "rate_per_second": 28,
              "bursts": [],
              "lifetime_ticks": [260, 360],
              "motion": {
                "kind": "ballistic",
                "speed": [0.45, 0.85],
                "cone_degrees": 72.0,
                "acceleration": [0.14, -0.18, 0.06]
              },
              "output": {
                "texture": "soft_flake",
                "blend": "alpha",
                "intensity": 1.1
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.03 },
                { "u": 0.15, "value": 0.075 },
                { "u": 0.85, "value": 0.07 },
                { "u": 1.0, "value": 0.015 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.92, 0.96, 1.0, 0.0] },
                { "u": 0.15, "value": [0.95, 0.98, 1.0, 0.88] },
                { "u": 0.82, "value": [0.88, 0.94, 1.0, 0.72] },
                { "u": 1.0, "value": [0.85, 0.92, 1.0, 0.0] }
              ]
            },
            {
              "id": "fine_snow",
              "anchor": "sky_canopy",
              "transform": {
                "translation": [0.0, 0.15, 0.0],
                "rotation": [1.0, 0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 480],
              "rate_per_second": 56,
              "bursts": [],
              "lifetime_ticks": [300, 420],
              "motion": {
                "kind": "ballistic",
                "speed": [0.35, 0.65],
                "cone_degrees": 85.0,
                "acceleration": [0.18, -0.12, -0.05]
              },
              "output": {
                "texture": "crisp_flake",
                "blend": "additive",
                "intensity": 0.85
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.02 },
                { "u": 0.2, "value": 0.038 },
                { "u": 1.0, "value": 0.01 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.85, 0.94, 1.0, 0.0] },
                { "u": 0.2, "value": [0.9, 0.96, 1.0, 0.65] },
                { "u": 1.0, "value": [0.8, 0.9, 1.0, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：高空 Anchor 定位、四元数 [1,0,0,0] 绕 X 轴翻转 180° 实现向下发射、轻柔侧风漂移以及双层大小雪花层次感。",
        "baked": false
      }
    }
  }
}
