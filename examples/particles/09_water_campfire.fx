{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "水中浮台与营火",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 960,
      "play_mode": "periodic",
      "seed": 1,
      "wind": [0.14, 0, 0],
      "resources": [
        {"id":"ember", "kind":"texture", "source":{"builtin":"soft_circle"}}
      ],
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
            "baffle_size": [1.7, 1.7],
            "pulse_interval_ticks": 180,
            "prewarm_steps": 30,
            "surface": {
              "color": [0.018, 0.35, 0.39],
              "absorption": [2.1, 0.5, 0.35],
              "roughness": 0.16,
              "opacity": 0.48,
              "refraction": 0.52
            },
            "tracer_count": 160,
            "feedback": false
          }
        }
      }, {
        "id": "fire", "name": "营火", "enabled": true,
        "kind": {
          "type": "fire_simulation",
          "definition": {
            "anchor": "root",
            "grid": {"voxel_size":0.08,"brick_size":"eight","velocity_divisor":"half","smoke_divisor":"half","scalar_correction":true,"max_voxels":262144,"cutoff":0.05,"ground":true},
            "flame": {"lifespan":0.65,"heat_rate":3.0,"smoke_rate":1.2,"expansion_rate":0.3,"cooling":0.62,"color":[1.0,1.0,1.0],"brightness":0.9,"opacity":1.0,"temperature":3200.0,"soot_glow":1.0},
            "smoke": {"dissipation":0.94,"color":[0.01850022,0.022173885,0.027320892],"density":7.11,"scattering":0.38,"shadow_density":3.5},
            "motion": {"buoyancy":4.7,"smoke_weight":0.12,"damping":0.1,"vorticity":3.2},
            "fuel": {"enabled":false,"ignition_heat":0.5,"burn_rate":4.0},
            "lighting": {"illuminate_scene":true,"intensity":12.27},
            "rendering": {"lighting_divisor":"quarter","filter":"quadratic","ray_steps":128,"half_resolution":true},
            "objects": [
              {"id":"campfire","name":"营火发射器","enabled":true,"kind":{
                "type":"emitter","position":[0.0,1.34,0.0],"rotation":[0.0,0.0,0.0],"shape":"disk","radius":0.56,"size":[1.0,1.0,1.0],
                "emission":{"flame":1.0,"heat":10.0,"smoke":0.0,"fuel":0.0},
                "burst_mode":false,"burst":{"radius":0.5,"charge":{"flame":1.0,"heat":2.0,"smoke":0.0,"fuel":0.0},"outward_speed":8.0,"variation_period":0.5,"variation_strength":0.0}
              }}
            ]
          }
        }
      }, {
        "id": "embers", "name": "上升火星", "enabled": true,
        "kind": { "type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "sparks", "anchor": "root", "space": "anchor_local",
              "transform": {
                "translation": [0, 1.42, 0],
                "rotation": [-0.7071067811865476, 0, 0, 0.7071067811865476],
                "scale": [1, 1, 1]
              },
              "window": [0, 960], "rate_per_second": 28, "bursts": [],
              "lifetime_ticks": [92, 190],
              "motion": {
                "kind": "ballistic", "speed": [1.5, 2.6],
                "cone_degrees": 23, "acceleration": [0, 0, -0.65]
              },
              "output": {"texture": "ember", "blend": "additive", "intensity": 2.8},
              "size_over_life": [
                {"u": 0, "value": 0.023}, {"u": 0.3, "value": 0.04},
                {"u": 1, "value": 0.008}
              ],
              "color_over_life": [
                {"u": 0, "value": [1, 0.82, 0.3, 0]},
                {"u": 0.16, "value": [1, 0.65, 0.14, 1]},
                {"u": 0.72, "value": [1, 0.23, 0.015, 0.85]},
                {"u": 1, "value": [0.8, 0.075, 0.01, 0]}
              ]
            }
          ]
        }}
      }]
    }
  }
}
