//! Connects the counter to the screen: F6, fading in and out, and loading pictures.

use crate::catalog::names;
use crate::coop::MATES;
use crate::draw::{self, Art, Scene};
use crate::fight::{Battle, View};
use crate::hotkey::{self, Hotkey};
use crate::{game, hooks, log, settings};
use hudhook::imgui::{Context, Ui};
use hudhook::{ImguiRenderLoop, RenderContext};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const FADE: f64 = 0.35;

pub struct Overlay {
    /// Where the game is loaded, or none when testing without it.
    game: Option<usize>,
    art: Option<Art>,
    /// The fight being shown or fading out.
    battle: Option<(Battle, View)>,
    alpha: f64,
    last_frame: f64,
    /// The hotkey, once it was seen up. A new one can still be down from being chosen.
    key_ready: Option<Hotkey>,
    boss: bool,
    up: bool,
}

impl Overlay {
    pub fn new(game: Option<usize>) -> Self {
        Self { game, art: None, battle: None, alpha: 0.0, last_frame: 0.0, key_ready: None, boss: false, up: false }
    }

    fn key_pressed(&mut self, key: Hotkey) -> bool {
        let down = key.is_down();
        let pressed = down && self.key_ready == Some(key);
        self.key_ready = (!down).then_some(key);
        pressed && in_front()
    }
}

/// Is the game the window being used? F6 in a browser shouldn't change anything here.
fn in_front() -> bool {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
        process == GetCurrentProcessId()
    }
}

impl ImguiRenderLoop for Overlay {
    fn initialize<'a>(&'a mut self, ctx: &mut Context, _: &'a mut dyn RenderContext) {
        ctx.set_ini_filename(None);
        let [width, height] = ctx.io().display_size;
        log::line(&format!("drawing on a {width}x{height} screen"));
        let art = Art::new(ctx, height, settings::now().size / 100.0);
        art.wanted.borrow_mut().extend(draw::always_needed());
        self.art = Some(art);
    }

    fn before_render<'a>(&'a mut self, _: &mut Context, graphics: &'a mut dyn RenderContext) {
        let Some(art) = &mut self.art else { return };
        for key in std::mem::take(art.wanted.get_mut()) {
            // A picture that can't load is remembered as missing, so it isn't retried every frame.
            art.textures.entry(key).or_insert_with(|| {
                let picture = names().picture(key)?;
                graphics.load_texture(&picture.rgba, picture.width, picture.height).ok()
            });
        }
    }

    fn render(&mut self, ui: &mut Ui) {
        let now = hooks::now();
        let config = settings::now();
        let catching = hotkey::catching(in_front());
        if let Some(key) = catching.flatten().filter(|key| *key != config.key) {
            settings::change(|c| c.key = key);
        }
        let pressed = self.key_pressed(config.key) && catching.is_none();
        self.game.into_iter().for_each(hooks::watch);
        let bosses = self.game.map(game::bosses).unwrap_or_default();
        let boss = !bosses.is_empty();
        if boss != self.boss {
            log::line(&if boss { format!("boss fight started, {bosses:?}") } else { "boss fight ended".into() });
            self.boss = boss;
        }
        let hud = self.game.and_then(game::hud_state);
        let shown = {
            let mut counter = hooks::COUNTER.lock().unwrap();
            counter.set_bosses(now, &bosses);
            counter.set_game_hud(now, hud);
            if pressed {
                counter.press(now);
                let view = counter.view;
                settings::change(|c| c.view = view);
            }
            counter.battle(now).map(|battle| (battle.clone(), counter.view))
        };
        if shown.is_some() != self.up {
            self.up = !self.up;
            log::line(&format!("card {}, game HUD {hud:?}", if self.up { "shown" } else { "gone" }));
        }
        let step = (now - self.last_frame) / FADE;
        self.last_frame = now;
        self.alpha = (self.alpha + if shown.is_some() { step } else { -step }).clamp(0.0, 1.0);
        self.battle = shown.or(self.battle.take()).filter(|_| self.alpha > 0.0);

        let (Some(art), screen) = (&self.art, ui.io().display_size) else { return };
        if let Some(caught) = catching {
            draw::hotkey(art, screen, config.key, caught);
        }
        let Some((battle, view)) = &self.battle else { return };
        let name = self.game.and_then(|base| unsafe { game::my_name(base) }).unwrap_or_else(|| "You".into());
        let mates = MATES.lock().unwrap().clone();
        let scene = Scene { battle, view: *view, name: &name, mates: &mates, now, alpha: self.alpha as f32 };
        draw::draw(art, names(), &config, screen, &scene);
    }
}
