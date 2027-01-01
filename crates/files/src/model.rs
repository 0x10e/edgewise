//! Models in three dimensions: drawn by the graphics card, as often as the screen shows a new picture, and only while they move.
//! The card is asked for when there is a model to show, and let go of with it.
use smooth_compose::Gfx;
use smooth_core::solid::{self, Corner, Part};
use smooth_motion::Motion;
use smooth_platform::image;
use smooth_shapes::color::Color;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::UI::Composition::{ContainerVisual, SpriteVisual, Visual};
use windows_numerics::{Vector2, Vector3};

/// The most a file may be, as all of it is read.
const MOST: u64 = 800 << 20;
/// Corners in one piece of memory. Not every card takes more than 128 MB at once.
const PIECE: usize = 3 * 1_400_000;
/// Half of the angle that is seen, as a sine: this far away a ball just fits.
const FAR: f32 = 3.3;

/// Light from the upper left and a little from everywhere, as if from behind whoever looks.
const SHADER: &str = r"
cbuffer C : register(b0) { float4 row[3]; float4 lens; float4 move; float4 use; }
Texture2D picture : register(t0); SamplerState smooth : register(s0);
struct I { float4 at : SV_Position; float3 p : P; float3 n : N; float2 uv : U; float4 c : C; };
I vs(float3 at : A, float4 n : N, float2 uv : U, float4 c : C) {
    I o; float4 a = float4(at, 1);
    o.p = float3(dot(row[0], a), dot(row[1], a), dot(row[2], a));
    o.n = float3(dot(row[0].xyz, n.xyz), dot(row[1].xyz, n.xyz), dot(row[2].xyz, n.xyz));
    float w = -o.p.z;
    o.at = float4(o.p.x * lens.x + move.x * w, o.p.y * lens.y + move.y * w, (w - lens.z) * lens.w, w);
    o.uv = uv; o.c = c; return o;
}
float4 ps(I i) : SV_Target {
    float3 v = normalize(-i.p), g = cross(ddx(i.p), ddy(i.p)), n = normalize(i.n);
    if (dot(g, v) < 0) g = -g;
    if (dot(n, g) < 0) n = -n;
    float4 c = i.c;
    if (use.x > 0) {
        float4 t = picture.Sample(smooth, i.uv);
        if (use.y > 0) clip(t.a - 0.4);
        c.rgb *= t.rgb;
    }
    float3 key = normalize(float3(-0.45, 0.65, 0.62));
    float l = 0.34 + 0.12 * n.y + 0.62 * saturate(dot(n, key)) + 0.16 * saturate(dot(n, normalize(float3(0.8, 0.1, 0.45))));
    return float4(c.rgb * l + 0.10 * pow(saturate(dot(n, normalize(v + key))), 36), c.a);
}";
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    row: [[f32; 4]; 3],
    lens: [f32; 4],
    shift: [f32; 4],
    uses: [f32; 4],
}

/// Everything about a model that the card has.
pub struct Model {
    device: ID3D11Device,
    now: ID3D11DeviceContext,
    corners: Vec<ID3D11Buffer>,
    parts: Vec<Part>,
    pictures: Vec<Option<ID3D11ShaderResourceView>>,
    constants: ID3D11Buffer,
    over: ID3D11BlendState,
    /// Nothing is seen of it, but it is known how far away it is.
    unseen: ID3D11BlendState,
    behind: ID3D11DepthStencilState,
    /// Triangles.
    pub count: usize,
}
fn compiled(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    type Compile = unsafe extern "system" fn(*const u8, usize, PCSTR, usize, usize, PCSTR, PCSTR, u32, u32, *mut Option<ID3DBlob>, *mut Option<ID3DBlob>) -> HRESULT;
    unsafe {
        let h = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f: Compile = std::mem::transmute(GetProcAddress(h, s!("D3DCompile")).ok_or(Error::from(E_FAIL))?);
        let (mut code, mut wrong) = (None, None);
        f(SHADER.as_ptr(), SHADER.len(), PCSTR::null(), 0, 0, entry, target, 0, 0, &mut code, &mut wrong).ok().inspect_err(|_| {
            if let Some(w) = &wrong {
                eprintln!("{}", String::from_utf8_lossy(std::slice::from_raw_parts(w.GetBufferPointer() as *const u8, w.GetBufferSize())));
            }
        })?;
        code.ok_or(E_FAIL.into())
    }
}
fn bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}
/// A file beside the model, by the name it has for it. Never one from somewhere else: a file could make this call a stranger.
fn beside(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let name = name.trim().replace('\\', "/");
    let file = name.rsplit('/').next()?;
    if file.is_empty() || file.contains(':') {
        return None;
    }
    let near = (!name.starts_with('/') && !name.contains(':')).then(|| dir.join(&name));
    let all = near.into_iter().chain([dir.join(file), dir.join("textures").join(file), dir.join("../textures").join(file)]);
    all.into_iter().find_map(|p| std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() < 256 << 20).then(|| std::fs::read(&p).ok())?)
}

impl Model {
    pub fn load(path: &str, ending: &str) -> Option<Model> {
        if std::fs::metadata(path).ok()?.len() > MOST {
            return None;
        }
        let b = std::fs::read(path).ok()?;
        let dir = Path::new(path).parent()?;
        let s = solid::read(ending, &b, &|n| beside(dir, n))?;
        drop(b);
        Model::new(s).inspect_err(|e| eprintln!("cannot draw a model: {e}")).ok()
    }
    fn new(s: solid::Solid) -> Result<Model> {
        unsafe {
            let (mut device, mut now) = (None, None);
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
                if D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut now)).is_ok() {
                    break;
                }
            }
            let (device, now) = (device.ok_or(Error::from(E_FAIL))?, now.ok_or(Error::from(E_FAIL))?);
            let (v, p) = (compiled(s!("vs"), s!("vs_4_0"))?, compiled(s!("ps"), s!("ps_4_0"))?);
            let (mut vs, mut ps, mut layout) = (None, None, None);
            device.CreateVertexShader(bytes(&v), None, Some(&mut vs))?;
            device.CreatePixelShader(bytes(&p), None, Some(&mut ps))?;
            let part =
                |name: PCSTR, format, at| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, Format: format, AlignedByteOffset: at, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, ..Default::default() };
            let parts = [
                part(s!("A"), DXGI_FORMAT_R32G32B32_FLOAT, 0),
                part(s!("N"), DXGI_FORMAT_R8G8B8A8_SNORM, 12),
                part(s!("U"), DXGI_FORMAT_R32G32_FLOAT, 16),
                part(s!("C"), DXGI_FORMAT_R8G8B8A8_UNORM, 24),
            ];
            device.CreateInputLayout(&parts, bytes(&v), Some(&mut layout))?;
            let corners = s.corners.chunks(PIECE).map(|c| {
                let d = D3D11_BUFFER_DESC { ByteWidth: size_of_val(c) as u32, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, ..Default::default() };
                let mut b = None;
                device.CreateBuffer(&d, Some(&D3D11_SUBRESOURCE_DATA { pSysMem: c.as_ptr() as _, ..Default::default() }), Some(&mut b))?;
                b.ok_or(E_FAIL.into())
            });
            let corners = corners.collect::<Result<_>>()?;
            let mut constants = None;
            device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Constants>() as u32, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut constants))?;
            let (mut over, mut unseen, mut behind, mut both, mut sampler) = (None, None, None, None, None);
            let mut d = D3D11_BLEND_DESC::default();
            d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
            };
            device.CreateBlendState(&d, Some(&mut over))?;
            d.RenderTarget[0].RenderTargetWriteMask = 0;
            device.CreateBlendState(&d, Some(&mut unseen))?;
            device.CreateDepthStencilState(
                &D3D11_DEPTH_STENCIL_DESC { DepthEnable: true.into(), DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO, DepthFunc: D3D11_COMPARISON_LESS_EQUAL, ..Default::default() },
                Some(&mut behind),
            )?;
            // Many models are open, and all of them have an inside.
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), MultisampleEnable: true.into(), ..Default::default() },
                Some(&mut both),
            )?;
            let wrap = D3D11_TEXTURE_ADDRESS_WRAP;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_ANISOTROPIC,
                    AddressU: wrap,
                    AddressV: wrap,
                    AddressW: wrap,
                    MaxAnisotropy: 8,
                    MaxLOD: f32::MAX,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            now.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            now.IASetInputLayout(&layout.ok_or(Error::from(E_FAIL))?);
            now.VSSetShader(&vs.ok_or(Error::from(E_FAIL))?, None);
            now.PSSetShader(&ps.ok_or(Error::from(E_FAIL))?, None);
            now.VSSetConstantBuffers(0, Some(std::slice::from_ref(&constants)));
            now.PSSetConstantBuffers(0, Some(std::slice::from_ref(&constants)));
            now.PSSetSamplers(0, Some(&[sampler]));
            now.RSSetState(&both.ok_or(Error::from(E_FAIL))?);
            let no = || Error::from(E_FAIL);
            let (constants, over, unseen, behind) = (constants.ok_or_else(no)?, over.ok_or_else(no)?, unseen.ok_or_else(no)?, behind.ok_or_else(no)?);
            let mut m = Model { device, now, corners, parts: s.parts, pictures: vec![], constants, over, unseen, behind, count: s.corners.len() / 3 };
            m.pictures = s.pictures.iter().map(|b| m.picture(b).ok()).collect();
            Ok(m)
        }
    }
    fn picture(&self, b: &[u8]) -> Result<ID3D11ShaderResourceView> {
        let p = image::decode_plain(b, 2048).or_else(|e| smooth_core::solid::tga(b).map(|(w, h, bgra)| image::Pixels { w, h, bgra }).ok_or(e))?;
        unsafe {
            let d = D3D11_TEXTURE2D_DESC {
                Width: p.w,
                Height: p.h,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            };
            let (mut t, mut v) = (None, None);
            self.device.CreateTexture2D(&d, None, Some(&mut t))?;
            let t = t.ok_or(Error::from(E_FAIL))?;
            self.now.UpdateSubresource(&t, 0, None, p.bgra.as_ptr() as _, p.w * 4, 0);
            self.device.CreateShaderResourceView(&t, None, Some(&mut v))?;
            let v = v.ok_or(Error::from(E_FAIL))?;
            self.now.GenerateMips(&v);
            Ok(v)
        }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.corners.clear();
        self.pictures.clear();
        // The card keeps what it was given until it has something to do again, and here it has not.
        unsafe {
            self.now.ClearState();
            self.now.Flush();
        }
    }
}

/// How it is turned, how close it is, and how fast that changes.
#[derive(Clone, Copy)]
struct Pose {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// Where it goes to.
    wanted: f32,
    shift: (f32, f32),
    speed: (f32, f32),
    last: Instant,
}
struct Targets {
    shown: ID3D11Texture2D,
    drawn: ID3D11Texture2D,
    color: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
}
/// A model in the window.
pub struct View {
    model: Model,
    swap: IDXGISwapChain1,
    visual: SpriteVisual,
    up: ContainerVisual,
    size: Cell<(u32, u32)>,
    targets: RefCell<Option<Targets>>,
    pose: Cell<Pose>,
    ground: Cell<Color>,
    held: Cell<bool>,
    still: bool,
}
impl View {
    pub fn new(gfx: &Gfx, model: Model, up: &ContainerVisual, over: &Visual, motion: &Motion) -> Result<View> {
        unsafe {
            let f: IDXGIFactory2 = model.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: 8,
                Height: 8,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = f.CreateSwapChainForComposition(&model.device, &d, None)?;
            let c = &gfx.compositor;
            let visual = c.CreateSpriteVisual()?;
            visual.SetBrush(&c.CreateSurfaceBrushWithSurface(&c.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)?)?)?;
            up.Children()?.InsertAbove(&visual, over)?;
            // It turns to where it can be seen best, and stays there.
            let (yaw, speed) = if motion.reduced { (-0.6, 0.0) } else { (-1.7, 1.1 * 3.5) };
            let pose = Pose { yaw, pitch: 0.34, zoom: 1.0, wanted: 1.0, shift: (0.0, 0.0), speed: (speed, 0.0), last: Instant::now() };
            Ok(View {
                model,
                swap,
                visual,
                up: up.clone(),
                size: Cell::new((8, 8)),
                targets: RefCell::new(None),
                pose: Cell::new(pose),
                ground: Cell::new(Color::BLACK),
                held: Cell::new(false),
                still: motion.reduced,
            })
        }
    }
    pub fn count(&self) -> usize {
        self.model.count
    }
    /// Where it is, in pixels.
    pub fn place(&self, y: f32, w: f32, h: f32, ground: Color) -> Result<()> {
        let px = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        self.visual.SetOffset(Vector3 { X: 0.0, Y: y, Z: 0.0 })?;
        self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
        self.ground.set(ground);
        if self.size.replace(px) != px || self.targets.borrow().is_none() {
            *self.targets.borrow_mut() = None;
            unsafe { self.model.now.OMSetRenderTargets(None, None) };
            unsafe { self.swap.ResizeBuffers(0, px.0, px.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))? };
            *self.targets.borrow_mut() = Some(self.make(px)?);
        }
        self.draw()
    }
    fn make(&self, (w, h): (u32, u32)) -> Result<Targets> {
        unsafe {
            let d = &self.model.device;
            let many = [8, 4, 2, 1].into_iter().find(|n| d.CheckMultisampleQualityLevels(DXGI_FORMAT_B8G8R8A8_UNORM, *n).is_ok_and(|q| q > 0)).unwrap_or(1);
            let texture = |format, bind: D3D11_BIND_FLAG| {
                let t = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: many, Quality: 0 },
                    BindFlags: bind.0 as u32,
                    ..Default::default()
                };
                let mut out = None;
                d.CreateTexture2D(&t, None, Some(&mut out))?;
                out.ok_or(Error::from(E_FAIL))
            };
            let (drawn, deep) = (texture(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?, texture(DXGI_FORMAT_D32_FLOAT, D3D11_BIND_DEPTH_STENCIL)?);
            let (mut color, mut depth) = (None, None);
            d.CreateRenderTargetView(&drawn, None, Some(&mut color))?;
            d.CreateDepthStencilView(&deep, None, Some(&mut depth))?;
            Ok(Targets { shown: self.swap.GetBuffer(0)?, drawn, color: color.ok_or(Error::from(E_FAIL))?, depth: depth.ok_or(Error::from(E_FAIL))? })
        }
    }
    /// A picture of how it is now.
    pub fn draw(&self) -> Result<()> {
        let t = self.targets.borrow();
        let Some(t) = &*t else { return Ok(()) };
        let (m, p, (w, h), g) = (&self.model, self.pose.get(), self.size.get(), self.ground.get());
        let ((sy, cy), (sp, cp)) = (p.yaw.sin_cos(), p.pitch.sin_cos());
        // First around what stands upright, then towards whoever looks.
        let row = [[cy, 0.0, sy, 0.0], [sp * sy, cp, -sp * cy, 0.0], [-cp * sy, sp, cp * cy, -FAR]];
        let close = (FAR * FAR - 1.0).sqrt() * p.zoom * 0.96;
        let (kx, ky) = if w > h { (h as f32 / w as f32, 1.0) } else { (1.0, w as f32 / h as f32) };
        let (near, far) = (FAR - 1.05, FAR + 1.05);
        let lens = [close * kx, close * ky, near, far / (far - near)];
        unsafe {
            let c = &m.now;
            c.OMSetRenderTargets(Some(&[Some(t.color.clone())]), &t.depth);
            c.ClearRenderTargetView(&t.color, &[g.r, g.g, g.b, 1.0]);
            c.ClearDepthStencilView(&t.depth, D3D11_CLEAR_DEPTH.0, 1.0, 0);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            // Of what can be seen through only the nearest is drawn: what of it comes first is a matter of chance.
            let clear = || m.parts.iter().filter(|p| p.clear);
            let all = m.parts.iter().filter(|p| !p.clear).map(|p| (p, None, None)).chain(clear().map(|p| (p, Some(&m.unseen), None))).chain(clear().map(|p| (p, Some(&m.over), Some(&m.behind))));
            for (part, blend, depth) in all {
                let picture = part.picture.and_then(|i| m.pictures.get(i).cloned().flatten());
                let yes = |b: bool| b as u8 as f32;
                let k = Constants { row, lens, shift: [p.shift.0, p.shift.1, 0.0, 0.0], uses: [yes(picture.is_some()), yes(part.holes), 0.0, 0.0] };
                c.UpdateSubresource(&m.constants, 0, None, &k as *const _ as _, 0, 0);
                c.PSSetShaderResources(0, Some(&[picture]));
                c.OMSetBlendState(blend, None, u32::MAX);
                c.OMSetDepthStencilState(depth, 0);
                let (mut from, mut left) = (part.from as usize, part.count as usize);
                while left > 0 {
                    let (i, at) = (from / PIECE, from % PIECE);
                    let n = left.min(PIECE - at);
                    c.IASetVertexBuffers(0, 1, Some(&Some(m.corners[i].clone())), Some(&(size_of::<Corner>() as u32)), Some(&0));
                    c.Draw(n as u32, at as u32);
                    (from, left) = (from + n, left - n);
                }
            }
            c.ResolveSubresource(&t.shown, 0, &t.drawn, 0, DXGI_FORMAT_B8G8R8A8_UNORM);
            self.swap.Present(0, DXGI_PRESENT(0)).ok()
        }
    }
    /// The next picture of what moves by itself. False when nothing does any more.
    pub fn step(&self) -> bool {
        let mut p = self.pose.get();
        let t = p.last.elapsed().as_secs_f32().min(0.05);
        p.last = Instant::now();
        if !self.held.get() {
            p.yaw += p.speed.0 * t;
            p.pitch = (p.pitch + p.speed.1 * t).clamp(-1.57, 1.57);
            let slow = (-3.5 * t).exp();
            p.speed = (p.speed.0 * slow, p.speed.1 * slow);
        }
        p.zoom *= (p.wanted / p.zoom).powf(1.0 - (-16.0 * t).exp());
        let on = self.held.get() || p.speed.0.abs().max(p.speed.1.abs()) > 0.01 || (p.wanted / p.zoom - 1.0).abs() > 0.001;
        self.pose.set(p);
        let _ = self.draw();
        on
    }
    /// Somebody takes hold of it or lets go.
    pub fn hold(&self, on: bool) {
        let mut p = self.pose.get();
        // Held still before it was let go: it stays.
        if on || self.still || p.last.elapsed().as_millis() > 60 {
            p.speed = (0.0, 0.0);
        }
        p.last = Instant::now();
        self.held.set(on);
        self.pose.set(p);
    }
    /// Turned or moved by so many pixels of the window.
    pub fn drag(&self, x: f32, y: f32, shift: bool) {
        let mut p = self.pose.get();
        if shift {
            let (w, h) = self.size.get();
            p.shift = ((p.shift.0 + x * 2.0 / w as f32).clamp(-p.zoom, p.zoom), (p.shift.1 - y * 2.0 / h as f32).clamp(-p.zoom, p.zoom));
        } else {
            let (a, b) = (x * 0.008, y * 0.008);
            let t = p.last.elapsed().as_secs_f32().max(0.002);
            p.yaw += a;
            p.pitch = (p.pitch + b).clamp(-1.57, 1.57);
            p.speed = ((p.speed.0 + a / t) / 2.0, (p.speed.1 + b / t) / 2.0);
            p.speed = (p.speed.0.clamp(-12.0, 12.0), p.speed.1.clamp(-12.0, 12.0));
            p.last = Instant::now();
        }
        self.pose.set(p);
    }
    pub fn zoom(&self, turns: f32) {
        let mut p = self.pose.get();
        p.wanted = (p.wanted * 1.2f32.powf(turns)).clamp(0.5, 30.0);
        if self.still {
            p.zoom = p.wanted;
        }
        if p.wanted <= 1.0 {
            p.shift = (0.0, 0.0);
        }
        self.pose.set(p);
    }
}
impl Drop for View {
    fn drop(&mut self) {
        let _ = self.up.Children().and_then(|c| c.Remove(&self.visual));
        *self.targets.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_beside_are_found_and_no_others() {
        let dir = std::env::temp_dir().join(format!("edgewise-model-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("textures")).unwrap();
        std::fs::write(dir.join("a.mtl"), b"a").unwrap();
        std::fs::write(dir.join("textures/b.png"), b"b").unwrap();
        let of = |n: &str| beside(&dir, n);
        assert_eq!(of("a.mtl").as_deref(), Some(&b"a"[..]));
        assert_eq!(of(r"C:\Users\somebody\b.png").as_deref(), Some(&b"b"[..]));
        assert_eq!(of(r"textures\b.png"), of("b.png"));
        assert!(of(r"\\somewhere\share\c.png").is_none() && of("").is_none() && of("a.mtl:x").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn the_shader_is_understood() {
        compiled(s!("vs"), s!("vs_4_0")).unwrap();
        compiled(s!("ps"), s!("ps_4_0")).unwrap();
    }
}
