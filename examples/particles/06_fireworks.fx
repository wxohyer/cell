{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "烟花升空绽放 (Fireworks)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 360,
      "play_mode": "periodic",
      "seed": 606,
      "resources": [
        {
          "id": "launch_streak",
          "kind": "texture",
          "source": { "builtin": "spark_streak" }
        },
        {
          "id": "burst_star",
          "kind": "texture",
          "source": { "builtin": "star_glow" }
        },
        {
          "id": "halo_ring",
          "kind": "texture",
          "source": { "builtin": "ring_wave" }
        }
      ],
      "anchors": [
        {
          "id": "launch_pad",
          "preview_transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0]
          }
        },
        {
          "id": "burst_apex",
          "preview_transform": {
            "translation": [0.0, 2.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0]
          }
        }
      ],
      "paths": [
        {
          "id": "ascent_arc",
          "segments": [
            [[0.0, 0.0, 0.0], [0.05, 0.65, 0.0], [-0.04, 1.35, 0.0], [0.0, 2.0, 0.0]]
          ]
        }
      ],
      "systems": [{
        "id": "particles", "name": "ParticleSystem", "enabled": true,
        "kind": { "type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "launch_trail",
              "anchor": "launch_pad",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 96],
              "rate_per_second": 96,
              "bursts": [],
              "lifetime_ticks": [48, 64],
              "motion": {
                "kind": "path",
                "path": "ascent_arc",
                "radius": 0.025
              },
              "output": {
                "texture": "launch_streak",
                "blend": "additive",
                "intensity": 2.4
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.05 },
                { "u": 0.6, "value": 0.07 },
                { "u": 1.0, "value": 0.015 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [1.0, 0.92, 0.65, 0.95] },
                { "u": 0.5, "value": [1.0, 0.62, 0.2, 0.7] },
                { "u": 1.0, "value": [0.9, 0.25, 0.05, 0.0] }
              ]
            },
            {
              "id": "main_burst",
              "anchor": "burst_apex",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [96, 98],
              "rate_per_second": 0,
              "bursts": [
                { "tick": 96, "count": 96 }
              ],
              "lifetime_ticks": [120, 168],
              "motion": {
                "kind": "ballistic",
                "speed": [1.2, 2.2],
                "cone_degrees": 180.0,
                "acceleration": [0.0, -1.35, 0.0]
              },
              "output": {
                "texture": "burst_star",
                "blend": "additive",
                "intensity": 3.4
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.085 },
                { "u": 0.2, "value": 0.075 },
                { "u": 0.75, "value": 0.045 },
                { "u": 1.0, "value": 0.008 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [1.0, 0.98, 0.85, 1.0] },
                { "u": 0.25, "value": [1.0, 0.78, 0.22, 0.95] },
                { "u": 0.65, "value": [1.0, 0.28, 0.58, 0.75] },
                { "u": 1.0, "value": [0.45, 0.12, 0.85, 0.0] }
              ]
            },
            {
              "id": "secondary_glitter",
              "anchor": "burst_apex",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [112, 114],
              "rate_per_second": 0,
              "bursts": [
                { "tick": 112, "count": 48 }
              ],
              "lifetime_ticks": [96, 144],
              "motion": {
                "kind": "ballistic",
                "speed": [0.55, 1.15],
                "cone_degrees": 180.0,
                "acceleration": [0.0, -0.75, 0.0]
              },
              "output": {
                "texture": "halo_ring",
                "blend": "additive",
                "intensity": 2.8
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.045 },
                { "u": 0.4, "value": 0.095 },
                { "u": 1.0, "value": 0.02 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.75, 0.95, 1.0, 0.0] },
                { "u": 0.15, "value": [0.65, 0.92, 1.0, 0.95] },
                { "u": 0.7, "value": [0.45, 0.75, 1.0, 0.6] },
                { "u": 1.0, "value": [0.25, 0.45, 0.95, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：多锚点与多阶段时间窗口编排（0..96 spark_streak 路径升空 → 96 star_glow 球形主爆 → 112 ring_wave 光环余晖）。",
        "baked": false
      }
    }
  }
}
