using System;
using System.IO;
using UnityEditor;
using UnityEngine;

// This file is copied into Assets/Editor of a new temporary project only.
public static class CellFxInteropSample
{
    public static void Render()
    {
        try
        {
            var root = Environment.GetEnvironmentVariable("CELL_FX_OUTPUT");
            if (String.IsNullOrEmpty(root)) throw new Exception("CELL_FX_OUTPUT missing");
            var frames = Path.Combine(root, "frames");
            Directory.CreateDirectory(frames);
            if (Directory.GetFiles(frames).Length != 0) throw new Exception("frame directory must be empty");
            PlayerSettings.colorSpace = ColorSpace.Linear;
            var psObject = new GameObject("Cell smoke Shuriken");
            psObject.transform.rotation = Quaternion.Euler(-90, 0, 0);
            var ps = psObject.AddComponent<ParticleSystem>();
            ps.Stop(true, ParticleSystemStopBehavior.StopEmittingAndClear);
            ps.useAutoRandomSeed = false;
            ps.randomSeed = 240913;
            var main = ps.main;
            main.duration = 2;
            main.loop = true;
            main.startLifetime = 1.8f;
            main.startSpeed = .85f;
            main.startSize = .28f;
            main.startColor = new Color(.38f, .58f, .88f, .65f);
            main.simulationSpace = ParticleSystemSimulationSpace.World;
            main.maxParticles = 128;
            var emission = ps.emission;
            emission.rateOverTime = 35;
            var shape = ps.shape;
            shape.enabled = true;
            shape.shapeType = ParticleSystemShapeType.Cone;
            shape.angle = 18;
            shape.radius = .07f;
            var color = ps.colorOverLifetime;
            color.enabled = true;
            var gradient = new Gradient();
            gradient.SetKeys(new[] { new GradientColorKey(Color.white, 0), new GradientColorKey(Color.white, 1) },
                new[] { new GradientAlphaKey(0, 0), new GradientAlphaKey(.8f, .15f), new GradientAlphaKey(0, 1) });
            color.color = gradient;
            var size = ps.sizeOverLifetime;
            size.enabled = true;
            size.size = new ParticleSystem.MinMaxCurve(1, AnimationCurve.Linear(0, .35f, 1, 1.8f));
            var renderer = psObject.GetComponent<ParticleSystemRenderer>();
            renderer.renderMode = ParticleSystemRenderMode.Billboard;
            renderer.sortMode = ParticleSystemSortMode.Distance;
            var shader = Shader.Find("Hidden/CellFxInteropSmoke");
            if (shader == null) throw new Exception("sample shader unavailable");
            var material = new Material(shader);
            renderer.sharedMaterial = material;
            var camera = new GameObject("Cell FX capture camera").AddComponent<Camera>();
            camera.transform.position = new Vector3(0, .85f, -5);
            camera.transform.rotation = Quaternion.identity;
            camera.orthographic = true;
            camera.orthographicSize = 1.1f;
            camera.clearFlags = CameraClearFlags.SolidColor;
            camera.backgroundColor = Color.clear;
            camera.allowHDR = true;
            camera.allowMSAA = false;
            // Linear float target avoids storing an sRGB-premultiplied intermediate.
            var target = new RenderTexture(124, 124, 24, RenderTextureFormat.ARGBFloat, RenderTextureReadWrite.Linear);
            target.Create();
            camera.targetTexture = target;
            var readback = new Texture2D(124, 124, TextureFormat.RGBAFloat, false, true);
            var png = new Texture2D(124, 124, TextureFormat.RGBA32, false, false);
            for (var frame = 0; frame < 16; frame++)
            {
                ps.Simulate(.4f + frame / 16f, true, true, true);
                camera.Render();
                RenderTexture.active = target;
                readback.ReadPixels(new Rect(0, 0, 124, 124), 0, 0);
                readback.Apply(false, false);
                var pixels = readback.GetPixels();
                for (var i = 0; i < pixels.Length; i++)
                {
                    var p = pixels[i];
                    // Shader and blend produced linear premultiplied RGB. PNG needs straight sRGB.
                    pixels[i] = p.a > 1e-7f
                        ? new Color(Mathf.LinearToGammaSpace(p.r / p.a), Mathf.LinearToGammaSpace(p.g / p.a),
                                    Mathf.LinearToGammaSpace(p.b / p.a), Mathf.Clamp01(p.a))
                        : Color.clear;
                }
                png.SetPixels(pixels);
                png.Apply(false, false);
                File.WriteAllBytes(Path.Combine(frames, $"frame_{frame:000}.png"), png.EncodeToPNG());
                Debug.Log($"CELL_FX_FRAME {frame + 1}/16 particles={ps.particleCount}");
            }
            File.WriteAllText(Path.Combine(root, "provenance.json"),
                "{\"source_tool\":\"Unity\",\"source_version\":\"" + Application.unityVersion +
                "\",\"source_engine\":\"Built-in Render Pipeline Camera.Render + Shuriken ParticleSystem\"," +
                "\"sample\":\"billboard smoke\",\"source_project\":\"" + Application.dataPath.Replace("\\", "/") +
                "\",\"baked\":true,\"bake_view\":\"fixed orthographic camera; particle simulation baked\"," +
                "\"license_note\":\"Procedural Cell acceptance fixture; no external content.\"}");
            RenderTexture.active = null;
            camera.targetTexture = null;
            target.Release();
            EditorApplication.Exit(0);
        }
        catch (Exception exception)
        {
            Debug.LogException(exception);
            EditorApplication.Exit(2);
        }
    }
}
