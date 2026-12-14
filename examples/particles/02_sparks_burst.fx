{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "电焊火花爆发 (Sparks Burst)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 240,
      "play_mode": "periodic",
      "seed": 202,
      "resources": [
        {
          "id": "spark_streak",
          "kind": "texture",
          "source": { "builtin": "spark_streak" }
        },
        {
          "id": "star_flash",
          "kind": "texture",
          "source": { "builtin": "star_glow" }
        }
      ],
      "anchors": [
        {
          "id": "weld_point",
          "preview_transform": {
            "translation": [0.0, 0.35, 0.0],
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
              "id": "spark_bursts",
              "anchor": "weld_point",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 240],
              "rate_per_second": 18,
              "bursts": [
                { "tick": 12, "count": 48 },
                { "tick": 96, "count": 64 },
                { "tick": 168, "count": 40 }
              ],
              "lifetime_ticks": [28, 62],
              "motion": {
                "kind": "ballistic",
                "speed": [1.4, 3.6],
                "cone_degrees": 115.0,
                "acceleration": [0.0, -5.8, 0.0]
              },
              "output": {
                "texture": "spark_streak",
                "blend": "additive",
                "intensity": 3.6
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.045 },
                { "u": 0.25, "value": 0.035 },
                { "u": 1.0, "value": 0.008 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [1.0, 0.98, 0.85, 1.0] },
                { "u": 0.25, "value": [1.0, 0.72, 0.22, 0.95] },
                { "u": 0.65, "value": [0.95, 0.28, 0.04, 0.65] },
                { "u": 1.0, "value": [0.35, 0.06, 0.01, 0.0] }
              ]
            },
            {
              "id": "core_flash",
              "anchor": "weld_point",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 240],
              "rate_per_second": 0,
              "bursts": [
                { "tick": 12, "count": 4 },
                { "tick": 96, "count": 5 },
                { "tick": 168, "count": 4 }
              ],
              "lifetime_ticks": [10, 16],
              "motion": {
                "kind": "ballistic",
                "speed": [0.05, 0.2],
                "cone_degrees": 180.0,
                "acceleration": [0.0, 0.0, 0.0]
              },
              "output": {
                "texture": "star_flash",
                "blend": "additive",
                "intensity": 4.5
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.14 },
                { "u": 0.3, "value": 0.28 },
                { "u": 1.0, "value": 0.04 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.92, 0.96, 1.0, 0.95] },
                { "u": 0.4, "value": [1.0, 0.82, 0.45, 0.65] },
                { "u": 1.0, "value": [1.0, 0.4, 0.1, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：多时间点 Burst 脉冲爆发、大锥角高速飞溅 + 强重力下坠；火花使用 spark_streak 拉长火星，爆点闪光使用 star_glow 星芒。",
        "baked": false
      }
    }
  }
}
