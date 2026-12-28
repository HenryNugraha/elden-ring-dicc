//! Runs the real overlay in a real DirectX 12 window (no game) and saves screenshots.
//! Only runs when DICC_SHOTS names a folder holding field.png, a picture to draw over.

use dicc::fight::{Event::*, Source::*, View};
use dicc::coop::{Mate, MATES};
use dicc::{config::{Config, Position}, hooks, overlay::Overlay, settings};
use hudhook::hooks::dx12::ImguiDx12Hooks;
use hudhook::imgui::{Context, TextureId, Ui};
use hudhook::{util, Hudhook, ImguiRenderLoop, RenderContext};
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: (u32, u32) = (2560, 1440);

/// The overlay with a picture of the game behind it.
struct OverField {
    overlay: Overlay,
    field: PathBuf,
    texture: Option<TextureId>,
}

impl ImguiRenderLoop for OverField {
    fn initialize<'a>(&'a mut self, ctx: &mut Context, graphics: &'a mut dyn RenderContext) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&self.field).unwrap())).read_info().unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        self.texture = graphics.load_texture(&rgba, info.width, info.height).ok();
        self.overlay.initialize(ctx, graphics);
    }
    fn before_render<'a>(&'a mut self, ctx: &mut Context, graphics: &'a mut dyn RenderContext) {
        self.overlay.before_render(ctx, graphics);
    }
    fn render(&mut self, ui: &mut Ui) {
        if let Some(texture) = self.texture {
            ui.get_background_draw_list().add_image(texture, [0.0, 0.0], ui.io().display_size).build();
        }
        self.overlay.render(ui);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

struct Screen {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    chain: IDXGISwapChain3,
    fence: ID3D12Fence,
    done: HANDLE,
    frame: u64,
}

impl Screen {
    unsafe fn open() -> Result<Self> {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance.into(), lpszClassName: w!("DiccTest"), ..Default::default() });
        let (width, height) = SIZE;
        // Never shown, so it can't get in the way of whatever is on the desktop.
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("DiccTest"), w!("DICC test"), WS_POPUP, 0, 0, width as i32, height as i32, None, None, Some(instance.into()), None)?;
        let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let device: ID3D12Device = util::try_out_ptr(|v| D3D12CreateDevice(&factory.EnumAdapters(0)?, D3D_FEATURE_LEVEL_11_0, v))?;
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
        list.Close()?;
        let chain = factory.CreateSwapChainForHwnd(
            &queue,
            hwnd,
            &DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                // Keeps a frame's picture after it was presented, so it can be read back.
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                ..Default::default()
            },
            None,
            None,
        )?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        Ok(Self { device, queue, allocator, list, chain: chain.cast()?, fence, done: CreateEventW(None, false, false, None)?, frame: 0 })
    }

    unsafe fn run(&mut self, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> Result<()> {
        self.allocator.Reset()?;
        self.list.Reset(&self.allocator, None)?;
        record(&self.list);
        self.list.Close()?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        self.frame += 1;
        self.queue.Signal(&self.fence, self.frame)?;
        self.fence.SetEventOnCompletion(self.frame, self.done)?;
        WaitForSingleObject(self.done, INFINITE);
        Ok(())
    }

    /// Presents frames for a while and returns which buffer was shown last.
    unsafe fn play(&mut self, frames: u32) -> Result<u32> {
        let mut shown = 0;
        for _ in 0..frames {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            self.run(|_| ())?;
            shown = self.chain.GetCurrentBackBufferIndex();
            self.chain.Present(0, DXGI_PRESENT(0)).ok()?;
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        Ok(shown)
    }

    unsafe fn save(&mut self, buffer: u32, path: &Path) -> Result<()> {
        let (width, height) = SIZE;
        let pitch = (width * 4).next_multiple_of(256);
        let picture: ID3D12Resource = self.chain.GetBuffer(buffer)?;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(pitch * height),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let copy: ID3D12Resource = util::try_out_ptr(|v| self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, v))?;
        self.run(|list| {
            let to = [util::create_barrier(&picture, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE)];
            let back = [util::create_barrier(&picture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT)];
            list.ResourceBarrier(&to);
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(picture.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let target = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(copy.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: width, Height: height, Depth: 1, RowPitch: pitch },
                    },
                },
            };
            list.CopyTextureRegion(&target, 0, 0, 0, &source, None);
            list.ResourceBarrier(&back);
        })?;
        let mut data = std::ptr::null_mut();
        copy.Map(0, None, Some(&mut data))?;
        let all = std::slice::from_raw_parts(data as *const u8, (pitch * height) as usize);
        let mut rgba: Vec<u8> = all.chunks(pitch as usize).flat_map(|row| &row[..width as usize * 4]).copied().collect();
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        let mut out = png::Encoder::new(std::fs::File::create(path).unwrap(), width, height);
        out.set_color(png::ColorType::Rgba);
        out.write_header().unwrap().write_image_data(&rgba).unwrap();
        Ok(())
    }
}

#[test]
fn draws() {
    let Ok(folder) = std::env::var("DICC_SHOTS").map(PathBuf::from) else { return };
    dicc::log::open(&folder.join("dicc.log"));
    dicc::catalog::load(Path::new("C:/Games/Elden Ring/ConvergenceER/mod"));
    unsafe {
        let mut screen = Screen::open().unwrap();
        screen.play(10).unwrap();
        let percent = std::env::var("DICC_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(settings::now().size);
        settings::change(|c| c.size = percent);
        let over = OverField { overlay: Overlay::new(None), field: folder.join("field.png"), texture: None };
        Hudhook::builder().with::<ImguiDx12Hooks>(over).build().apply().unwrap();
        let blank = screen.play(60).unwrap();
        screen.save(blank, &folder.join("0-no-fight.png")).unwrap();

        // The menu's button is asking for a new hotkey, until it gives up.
        dicc::hotkey::start_catching();
        let asking = screen.play(10).unwrap();
        screen.save(asking, &folder.join("0-hotkey.png")).unwrap();
        while dicc::hotkey::catching(false).is_some() {
            screen.play(30).unwrap();
        }

        // The menu was used before any fight.
        hooks::COUNTER.lock().unwrap().preview(hooks::now());
        let empty = screen.play(45).unwrap();
        screen.save(empty, &folder.join("0-preview.png")).unwrap();
        // The fight below is dated back to before this program started.
        *hooks::COUNTER.lock().unwrap() = Default::default();

        let start = hooks::now() - 9.0;
        let fight = [
            (0.0, Dealt(Weapon(177_760_000), 3823)), (0.9, Dealt(Weapon(9_270_000), 1204)), (1.7, Taken(Enemy(43_510_000, 1), 496)), (2.6, Dealt(Spell(4000), 912)),
            (3.4, Dealt(Status(6), 1450)), (4.2, Healed(Item(1001), 620)), (5.1, Dealt(SpiritAsh(121_000_000), 1640)), (6.0, Dealt(Weapon(177_760_000), 2110)),
            (6.8, Dealt(Weapon(177_760_000), 1987)), (7.7, Dealt(Skill(100), 2388)), (8.3, Worn(Status(5), 212)), (8.4, Taken(Enemy(43_510_000, 1), 141)), (8.4, Taken(Enemy(43_510_000, 2), 98)), (8.5, Healed(Spell(6420), 195)), (8.6, Taken(Enemy(43_510_000, 1), 141)), (8.7, Taken(Fall, 302)), (8.95, Dealt(Weapon(9_270_000), 1377)),
        ];
        fight.iter().for_each(|(t, e)| hooks::COUNTER.lock().unwrap().record(start + t, *e));
        hooks::COUNTER.lock().unwrap().view = View::Feed;
        let usual = settings::now();
        let settings_to_try = [
            ("s-size-50", Config { size: 50.0, ..usual }),
            ("s-size-150", Config { size: 150.0, ..usual }),
            ("s-opacity-40", Config { opacity: 40.0, ..usual }),
            ("s-top-right", Config { position: Position::TopRight, ..usual }),
            ("s-bottom-right", Config { position: Position::BottomRight, ..usual }),
            ("s-left-low", Config { position: Position::Custom, x: 1100.0, y: 1000.0, ..usual }),
            ("s-left-bottom", Config { position: Position::Custom, bottom: true, x: 1100.0, y: 40.0, ..usual }),
            ("s-bottom-too-high", Config { position: Position::Custom, bottom: true, y: 1000.0, ..usual }),
            ("l-top", Config { position: Position::TopLeft, ..usual }),
            ("l-middle", Config { position: Position::MiddleLeft, ..usual }),
            ("l-bottom", Config { position: Position::BottomLeft, ..usual }),
            ("s-too-far", Config { position: Position::Custom, x: 1900.0, size: 150.0, ..usual }),
        ];
        for (name, wanted) in settings_to_try {
            settings::change(|c| *c = wanted);
            hooks::COUNTER.lock().unwrap().preview(hooks::now());
            let buffer = screen.play(40).unwrap();
            screen.save(buffer, &folder.join(format!("{name}.png"))).unwrap();
        }
        settings::change(|c| *c = usual);
        hooks::COUNTER.lock().unwrap().view = View::Slots;
        let slots = screen.play(45).unwrap();
        screen.save(slots, &folder.join("1-slots.png")).unwrap();
        hooks::COUNTER.lock().unwrap().view = View::Feed;
        let feed = screen.play(45).unwrap();
        screen.save(feed, &folder.join("2-feed.png")).unwrap();

        // The same fight with friends.
        let mate = |id: u64, name: &str, up: bool| Mate { id, name: name.into(), chr: 0, handle: 0, up: Some(up) };
        let at = hooks::now();
        {
            let mut counter = hooks::COUNTER.lock().unwrap();
            let theirs = [
                (7, Dealt(Spell(4602), 5210)), (7, Dealt(Weapon(97_300_000), 2904)), (7, Taken(Enemy(46_900_000, 1), 1180)), (7, Healed(Spell(6420), 800)), (7, Dealt(Burn(9020), 640)),
                (8, Dealt(Weapon(1_000_000), 1533)), (8, Dealt(Item(300), 410)), (8, Taken(Fall, 96)), (9, Dealt(Spell(4000), 777)), (10, Taken(Enemy(0, 0), 300)), (11, Healed(Other, 55)),
            ];
            theirs.iter().enumerate().for_each(|(i, (id, e))| counter.record_for(at - 1.0 + i as f64 * 0.05, *id, *e));
            counter.enemy_lost(at, 58_000);
        }
        let parties = [
            ("3-two", vec![mate(7, "Aldric", true)]),
            ("4-two-missing", vec![mate(7, "Aldric", false)]),
            ("5-three", vec![mate(7, "Aldric", true), mate(8, "Longest Name Xyz", true)]),
            ("6-three-both-missing", vec![mate(7, "Aldric", false), mate(8, "Longest Name Xyz", false)]),
            ("7-six", vec![mate(7, "Aldric", true), mate(8, "Longest Name Xyz", true), mate(9, "Mira", true), mate(10, "Oren", true), mate(11, "Sable", true)]),
            ("8-six-two-missing", vec![mate(7, "Aldric", true), mate(8, "Longest Name Xyz", false), mate(9, "Mira", true), mate(10, "Oren", false), mate(11, "Sable", true)]),
        ];
        for (name, mates) in parties {
            *MATES.lock().unwrap() = mates;
            for (position, place) in [(Position::MiddleRight, ""), (Position::BottomRight, "-bottom")] {
                settings::change(|c| c.position = position);
                // Saving pictures takes longer than a fight lingers.
                hooks::COUNTER.lock().unwrap().preview(hooks::now());
                let buffer = screen.play(40).unwrap();
                screen.save(buffer, &folder.join(format!("{name}{place}.png"))).unwrap();
            }
        }

        // On the left with a friend, and with a full session.
        for (name, count) in [("two", 1), ("four", 3), ("six", 5)] {
            *MATES.lock().unwrap() = [(7, "Aldric"), (8, "Longest Name Xyz"), (9, "Mira"), (10, "Oren"), (11, "Sable")][..count].iter().map(|(id, name)| mate(*id, name, true)).collect();
            for (position, place) in [(Position::TopLeft, "top"), (Position::MiddleLeft, "middle"), (Position::BottomLeft, "bottom")] {
                settings::change(|c| c.position = position);
                hooks::COUNTER.lock().unwrap().preview(hooks::now());
                let buffer = screen.play(40).unwrap();
                screen.save(buffer, &folder.join(format!("l-{name}-{place}.png"))).unwrap();
            }
        }

        // Friend 7 went off to a fight of their own before this one began, friend 8 is here.
        let now = hooks::now();
        {
            let mut counter = hooks::COUNTER.lock().unwrap();
            *counter = Default::default();
            counter.set_near(now, 7, false);
            counter.record_for(now, 7, Dealt(Spell(4602), 5210));
            fight.iter().for_each(|(t, e)| counter.record(now - 9.0 + t, *e));
            counter.record_for(now, 8, Dealt(Weapon(1_000_000), 1533));
            counter.enemy_lost(now, 20_000);
        }
        *MATES.lock().unwrap() = vec![mate(7, "Aldric", false), mate(8, "Mira", true)];
        settings::change(|c| c.position = Position::MiddleRight);
        let buffer = screen.play(40).unwrap();
        screen.save(buffer, &folder.join("9-one-away.png")).unwrap();
        // Now they arrive, with everything they did so far.
        *MATES.lock().unwrap() = vec![mate(7, "Aldric", true), mate(8, "Mira", true)];
        hooks::COUNTER.lock().unwrap().set_near(hooks::now(), 7, true);
        let buffer = screen.play(40).unwrap();
        screen.save(buffer, &folder.join("9-they-arrived.png")).unwrap();
    }
}
