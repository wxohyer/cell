{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "能量环绕轨迹 (Magic Orbit)",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 360,
      "play_mode": "periodic",
      "seed": 303,
      "resources": [
        {
          "id": "star_orb",
          "kind": "texture",
          "source": { "builtin": "star_glow" }
        },
        {
          "id": "soft_orb",
          "kind": "texture",
          "source": { "builtin": "soft_circle" }
        }
      ],
      "anchors": [
        {
          "id": "core",
          "preview_transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0]
          }
        }
      ],
      "paths": [
        {
          "id": "helix_a",
          "segments": [
            [[0.65, 0.0, 0.0], [0.65, 0.15, 0.36], [0.36, 0.30, 0.65], [0.0, 0.45, 0.65]],
            [[0.0, 0.45, 0.65], [-0.36, 0.60, 0.65], [-0.65, 0.75, 0.36], [-0.65, 0.90, 0.0]],
            [[-0.65, 0.90, 0.0], [-0.65, 1.05, -0.36], [-0.36, 1.20, -0.65], [0.0, 1.35, -0.65]],
            [[0.0, 1.35, -0.65], [0.36, 1.50, -0.65], [0.65, 1.65, -0.36], [0.65, 1.80, 0.0]]
          ]
        },
        {
          "id": "helix_b",
          "segments": [
            [[-0.65, 0.0, 0.0], [-0.65, 0.15, -0.36], [-0.36, 0.30, -0.65], [0.0, 0.45, -0.65]],
            [[0.0, 0.45, -0.65], [0.36, 0.60, -0.65], [0.65, 0.75, -0.36], [0.65, 0.90, 0.0]],
            [[0.65, 0.90, 0.0], [0.65, 1.05, 0.36], [0.36, 1.20, 0.65], [0.0, 1.35, 0.65]],
            [[0.0, 1.35, 0.65], [-0.36, 1.50, 0.65], [-0.65, 1.65, 0.36], [-0.65, 1.80, 0.0]]
          ]
        }
      ],
      "systems": [{
        "id": "particles", "name": "ParticleSystem", "enabled": true,
        "kind": { "type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "orbit_cyan",
              "anchor": "core",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 360],
              "rate_per_second": 72,
              "bursts": [],
              "lifetime_ticks": [168, 192],
              "motion": {
                "kind": "path",
                "path": "helix_a",
                "radius": 0.045
              },
              "output": {
                "texture": "star_orb",
                "blend": "additive",
                "intensity": 2.2
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.03 },
                { "u": 0.35, "value": 0.11 },
                { "u": 0.8, "value": 0.085 },
                { "u": 1.0, "value": 0.01 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [0.15, 0.85, 1.0, 0.0] },
                { "u": 0.15, "value": [0.2, 0.9, 1.0, 0.95] },
                { "u": 0.75, "value": [0.38, 0.45, 1.0, 0.7] },
                { "u": 1.0, "value": [0.6, 0.25, 1.0, 0.0] }
              ]
            },
            {
              "id": "orbit_gold",
              "anchor": "core",
              "transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "scale": [1.0, 1.0, 1.0]
              },
              "space": "anchor_local",
              "window": [0, 360],
              "rate_per_second": 72,
              "bursts": [],
              "lifetime_ticks": [168, 192],
              "motion": {
                "kind": "path",
                "path": "helix_b",
                "radius": 0.045
              },
              "output": {
                "texture": "soft_orb",
                "blend": "additive",
                "intensity": 2.0
              },
              "size_over_life": [
                { "u": 0.0, "value": 0.03 },
                { "u": 0.35, "value": 0.10 },
                { "u": 0.8, "value": 0.08 },
                { "u": 1.0, "value": 0.01 }
              ],
              "color_over_life": [
                { "u": 0.0, "value": [1.0, 0.88, 0.35, 0.0] },
                { "u": 0.15, "value": [1.0, 0.82, 0.28, 0.95] },
                { "u": 0.75, "value": [1.0, 0.45, 0.65, 0.7] },
                { "u": 1.0, "value": [0.9, 0.2, 0.8, 0.0] }
              ]
            }
          ]
        }}
      }],
      "surfaces": [],
      "metadata": {
        "description": "学习要点：Motion::Path 沿多段 C0 连续三次贝塞尔曲线运动、radius 路径管状散布，搭配 star_glow 与 soft_circle 区分双螺旋。",
        "baked": false
      }
    }
  }
}
