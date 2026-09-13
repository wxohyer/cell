Shader "Hidden/CellFxInteropSmoke"
{
    SubShader
    {
        Tags { "Queue"="Transparent" "RenderType"="Transparent" }
        Pass
        {
            Blend One OneMinusSrcAlpha
            ZWrite Off
            Cull Off
            CGPROGRAM
            #pragma vertex vert
            #pragma fragment frag
            #include "UnityCG.cginc"
            struct Input { float4 vertex: POSITION; float4 color: COLOR; float2 uv: TEXCOORD0; };
            struct Output { float4 vertex: SV_POSITION; float4 color: COLOR; float2 uv: TEXCOORD0; };
            Output vert(Input v)
            {
                Output o;
                o.vertex = UnityObjectToClipPos(v.vertex);
                o.color = v.color;
                o.uv = v.uv;
                return o;
            }
            float4 frag(Output i): SV_Target
            {
                float2 p = i.uv * 2 - 1;
                float r2 = dot(p, p);
                float a = i.color.a * saturate(1 - r2) * exp(-3 * r2);
                return float4(i.color.rgb * a, a);
            }
            ENDCG
        }
    }
}
