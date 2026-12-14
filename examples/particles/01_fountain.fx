{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "喷泉水流 (Fountain)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 360,
      "play_mode": "periodic",
      "seed": 101,
      "resources": [
        {
          "id": "water_drop",
          "kind": "texture",
          "source": { "builtin": "hard_circle" }
        },
        {
          "id": "soft_mist",
          "kind": "texture",
          "source": { "builtin": "soft_circle" }
        }
      ],
      "anchors": [
        {
          "id": "nozzle",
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
              "id": "water_jet",
              "anchor": "nozzle",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 360],
              "rate_per_second": 90,
              "bursts": [],
              "lifetime_ticks": [132, 168],
              "motion": {
                "kind": "ballistic",
                "speed": [2.2, 2.8],
                "cone_degrees": 12.0,
                "acceleration": [0.0, -3.6, 0.0]
              },
              "output": {
                "texture": "water_drop",
                "blend": "additive",
                "intensity": 1.35
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.045 },
                { "u": 0.45, "value": 0.085 },
                { "u": 1.0, "value": 0.03 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.78, 0.94, 1.0, 0.0] },
                { "u": 0.12, "value": [0.72, 0.92, 1.0, 0.85] },
                { "u": 0.75, "value": [0.35, 0.72, 0.98, 0.55] },
                { "u": 1.0, "value": [0.2, 0.55, 0.9, 0.0] }
              ]
            },
            {
              "id": "splash_mist",
              "anchor": "nozzle",
              "transform": {
                "translation": [0.0, 0.04, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 360],
              "rate_per_second": 28,
              "bursts": [],
              "lifetime_ticks": [84, 120],
              "motion": {
                "kind": "ballistic",
                "speed": [0.35, 0.75],
                "cone_degrees": 68.0,
                "acceleration": [0.0, -0.45, 0.0]
              },
              "output": {
                "texture": "soft_mist",
                "blend": "alpha",
                "intensity": 0.9
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.08 },
                { "u": 0.5, "value": 0.22 },
                { "u": 1.0, "value": 0.34 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.82, 0.94, 1.0, 0.0] },
                { "u": 0.2, "value": [0.8, 0.92, 1.0, 0.28] },
                { "u": 1.0, "value": [0.7, 0.88, 1.0, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：Ballistic 弹道运动、窄锥角高速喷射 + 强重力抛物线；水柱使用 hard_circle 硬边水滴，底部水雾使用 soft_circle 柔光圆点。",
        "baked": false
      }
    }
  }
}
