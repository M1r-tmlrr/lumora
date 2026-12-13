
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::core::{PCSTR, Result, s};

const HLSL: &str = r#"
cbuffer Params : register(b0) {
    float4 uv_rect;
    float4 params;
};
Texture2D tex : register(t0);
SamplerState lin : register(s0);

struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };

V vs(uint id : SV_VertexID) {
    V o;
    float2 t = float2((id << 1) & 2, id & 2);
    o.uv = t;
    o.pos = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

float4 downscale(V i) : SV_Target {
    float2 uv = uv_rect.xy + i.uv * uv_rect.zw;
    float2 d = params.xy;
    float3 c = tex.Sample(lin, uv + float2(-d.x, -d.y)).rgb
             + tex.Sample(lin, uv + float2( d.x, -d.y)).rgb
             + tex.Sample(lin, uv + float2(-d.x,  d.y)).rgb
             + tex.Sample(lin, uv + float2( d.x,  d.y)).rgb;
    return float4(c * 0.25, 1);
}

float3 at(int2 p, int2 size) {
    return tex.Load(int3(clamp(p, int2(0, 0), size - 1), 0)).rgb;
}

float4 cas(V i) : SV_Target {
    uint w, h;
    tex.GetDimensions(w, h);
    int2 size = int2(w, h);
    int2 p = int2(i.pos.xy);
    float3 c = at(p, size);
    float3 n = at(p + int2(0, -1), size);
    float3 s = at(p + int2(0, 1), size);
    float3 e = at(p + int2(1, 0), size);
    float3 o = at(p + int2(-1, 0), size);
    float3 mn = min(c, min(min(n, s), min(e, o)));
    float3 mx = max(c, max(max(n, s), max(e, o)));
    float3 amp = sqrt(saturate(min(mn, 1.0 - mx) / max(mx, 1e-5)));
    float3 wgt = amp * (-1.0 / lerp(8.0, 5.0, params.z));
    float3 r = (c + (n + s + e + o) * wgt) / (1.0 + 4.0 * wgt);
    return float4(saturate(r), 1);
}
"#;

#[repr(C)]
struct Params {
    uv_rect: [f32; 4],
    params: [f32; 4],
}

pub struct Pipeline {
    vs: ID3D11VertexShader,
    downscale: ID3D11PixelShader,
    cas: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    cb: ID3D11Buffer,
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let r = D3DCompile(
            HLSL.as_ptr() as _,
            HLSL.len(),
            s!("lumora"),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(e) = r {
            if let Some(err) = errors {
                let msg = std::slice::from_raw_parts(err.GetBufferPointer() as *const u8, err.GetBufferSize());
                crate::log(&format!("shader: {}", String::from_utf8_lossy(msg)));
            }
            return Err(e);
        }
        let code = code.expect("D3DCompile gave code");
        Ok(std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()).to_vec())
    }
}

impl Pipeline {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        unsafe {
            let mut vs = None;
            device.CreateVertexShader(&compile(s!("vs"), s!("vs_4_0"))?, None, Some(&mut vs))?;
            let mut downscale = None;
            device.CreatePixelShader(&compile(s!("downscale"), s!("ps_4_0"))?, None, Some(&mut downscale))?;
            let mut cas = None;
            device.CreatePixelShader(&compile(s!("cas"), s!("ps_4_0"))?, None, Some(&mut cas))?;

            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&desc, Some(&mut sampler))?;

            let desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Params>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut cb = None;
            device.CreateBuffer(&desc, None, Some(&mut cb))?;

            Ok(Self {
                vs: vs.expect("vertex shader"),
                downscale: downscale.expect("pixel shader"),
                cas: cas.expect("pixel shader"),
                sampler: sampler.expect("sampler"),
                cb: cb.expect("constant buffer"),
            })
        }
    }
}

pub struct Surface {
    pub tex: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

impl Surface {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut tex = None;
            device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex = tex.expect("texture");
            let mut rtv = None;
            device.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
            let mut srv = None;
            device.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            Ok(Self { tex, rtv: rtv.expect("rtv"), srv: srv.expect("srv"), width, height })
        }
    }
}

pub struct Output {
    pub chain: IDXGISwapChain1,
    back: ID3D11RenderTargetView,
    mid: Surface,
    pub width: u32,
    pub height: u32,
}

impl Output {
    pub fn new(device: &ID3D11Device, chain: IDXGISwapChain1, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let buffer: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut back = None;
            device.CreateRenderTargetView(&buffer, None, Some(&mut back))?;
            Ok(Self { chain, back: back.expect("rtv"), mid: Surface::new(device, width, height)?, width, height })
        }
    }
}

pub fn draw(
    ctx: &ID3D11DeviceContext,
    p: &Pipeline,
    frame: &Surface,
    out: &Output,
    src: [f32; 4],
    dst: [f32; 4],
    sharpness: f32,
) {
    unsafe {
        ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.IASetInputLayout(None);
        ctx.VSSetShader(&p.vs, None);
        ctx.PSSetSamplers(0, Some(&[Some(p.sampler.clone())]));
        ctx.PSSetConstantBuffers(0, Some(&[Some(p.cb.clone())]));

        let (dw, dh) = (dst[2].max(1.0), dst[3].max(1.0));
        let params = Params {
            uv_rect: src,
            params: [0.25 * src[2] / dw, 0.25 * src[3] / dh, sharpness, 0.0],
        };
        ctx.UpdateSubresource(&p.cb, 0, None, &params as *const _ as _, 0, 0);

        let first = if sharpness > 0.0 { &out.mid.rtv } else { &out.back };
        ctx.ClearRenderTargetView(first, &[0.0, 0.0, 0.0, 1.0]);
        ctx.OMSetRenderTargets(Some(&[Some(first.clone())]), None);
        ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
            TopLeftX: dst[0],
            TopLeftY: dst[1],
            Width: dw,
            Height: dh,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]));
        ctx.PSSetShader(&p.downscale, None);
        ctx.PSSetShaderResources(0, Some(&[Some(frame.srv.clone())]));
        ctx.Draw(3, 0);

        if sharpness > 0.0 {
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(Some(&[Some(out.back.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: out.width as f32,
                Height: out.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            ctx.PSSetShader(&p.cas, None);
            ctx.PSSetShaderResources(0, Some(&[Some(out.mid.srv.clone())]));
            ctx.Draw(3, 0);
        }
        ctx.PSSetShaderResources(0, Some(&[None]));
        ctx.OMSetRenderTargets(None, None);
    }
}

