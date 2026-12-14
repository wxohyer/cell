{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "Engine Cycle Teaching",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 960,
      "play_mode": "periodic",
      "seed": 42,
      "resources": [
        {"id": "smoke", "kind": "texture", "source": {"alias": "fx.smoke"}},
        {"id": "spark", "kind": "texture", "source": {"alias": "fx.spark"}},
        {"id": "flow", "kind": "texture", "source": {"alias": "fx.flow"}}
      ],
      "anchors": [
        {"id": "engine", "preview_transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]}},
        {"id": "plug", "preview_transform": {"translation": [0,0.1,0], "rotation": [0,0,0,1], "scale": [1,1,1]}}
      ],
      "paths": [
        {"id": "inlet", "segments": [[[-0.12,0.12,0],[-0.07,0.12,0],[-0.02,0.1,0],[0,0.04,0]]]},
        {"id": "outlet", "segments": [[[0,0.08,0],[0.03,0.12,0],[0.07,0.12,0],[0.16,0.16,0]]]}
      ],
      "systems": [{
        "id": "particles", "name": "ParticleSystem", "enabled": true,
        "kind": { "type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "intake", "anchor": "engine", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [0,240], "rate_per_second": 160, "bursts": [], "lifetime_ticks": [72,96],
              "motion": {"kind": "path", "path": "inlet", "radius": 0.006},
              "output": {"texture": "smoke", "blend": "alpha", "intensity": 1},
              "size_over_life": [{"u":0,"value":0.008},{"u":1,"value":0.014}],
              "color_over_life": [{"u":0,"value":[0.05,0.25,1,0]},{"u":0.15,"value":[0.05,0.25,1,0.45]},{"u":1,"value":[0.2,0.5,1,0]}]
            },
            {
              "id": "ignition", "anchor": "plug", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [480,481], "rate_per_second": 0, "bursts": [{"tick":480,"count":24}], "lifetime_ticks": [6,12],
              "motion": {"kind":"ballistic","speed":[0.1,0.3],"cone_degrees":180,"acceleration":[0,0,0]},
              "output": {"texture":"spark","blend":"additive","intensity":4},
              "size_over_life": [{"u":0,"value":0.004},{"u":1,"value":0}],
              "color_over_life": [{"u":0,"value":[1,0.8,0.3,1]},{"u":1,"value":[1,0.2,0.02,0]}]
            },
            {
              "id": "exhaust", "anchor": "engine", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [720,960], "rate_per_second": 120, "bursts": [], "lifetime_ticks": [96,120],
              "motion": {"kind":"path","path":"outlet","radius":0.007},
              "output": {"texture":"smoke","blend":"alpha","intensity":1},
              "size_over_life": [{"u":0,"value":0.008},{"u":1,"value":0.025}],
              "color_over_life": [{"u":0,"value":[1,0.08,0.02,0]},{"u":0.1,"value":[1,0.08,0.02,0.5]},{"u":0.65,"value":[0.3,0.3,0.3,0.3]},{"u":1,"value":[0.3,0.3,0.3,0]}]
            }
          ]
        }}
      }],
      "surfaces": [
        {
          "id":"cylinder-flow","anchor":"engine",
          "transform":{"translation":[0,0.08,0],"rotation":[0,0,0,1],"scale":[1,1,1]},
          "window":[240,720],
          "geometry":{"kind":"cylinder_shell","radius":0.03,"height":0.08,"segments":24,"pivot":"top"},
          "output":{
            "texture":"flow","blend":"additive","intensity":1.5,
            "uv":{"scale":[2,1],"offset":[0,0],"rotation_degrees":0,"scroll_per_second":[0,0.8],"rotation_speed_degrees":0,"address":"repeat"}
          },
          "color_over_phase":[{"u":0,"value":[0.05,0.3,1,0]},{"u":0.49,"value":[0.05,0.3,1,0.3]},{"u":0.5,"value":[1,0.15,0.02,0.8]},{"u":1,"value":[1,0.08,0.02,0]}],
          "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":0.5,"value":[1,0.2,1]},{"u":1,"value":[1,1,1]}]
        }
      ],
      "metadata":{"description":"Four-stroke teaching approximation; anchor and path calibration required.","baked":false}
    }
  }
}
