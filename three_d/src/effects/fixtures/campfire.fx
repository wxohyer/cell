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
      "surfaces": [],
      "systems": [{
        "id": "fire", "name": "FireSimulation", "enabled": true,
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
                "type":"emitter","position":[0.0,0.27,0.0],"rotation":[0.0,0.0,0.0],"shape":"disk","radius":0.8,"size":[1.0,1.0,1.0],
                "emission":{"flame":1.0,"heat":10.0,"smoke":0.0,"fuel":0.0},
                "burst_mode":false,"burst":{"radius":0.5,"charge":{"flame":1.0,"heat":2.0,"smoke":0.0,"fuel":0.0},"outward_speed":8.0,"variation_period":0.5,"variation_strength":0.0}
              }}
            ]
          }
        }
      }]
    }
  }
}
