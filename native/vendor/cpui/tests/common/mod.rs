//! Drives apps offscreen for integration tests, finding widgets in the accessibility tree.
//!
//! Motion is off, and press and release take a frame each. Tests needing clocks, motion or other
//! frame orders have their own drivers.

// Each test crate uses only part of this.
#![allow(dead_code)]

use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Context, FrameOutput, Key, Offscreen, Theme};

pub struct Driver<A: App> {
    pub r: Offscreen,
    pub ctx: Context,
    pub app: A,
}

impl<A: App> Driver<A> {
    /// Runs `app` in a 400 × 300 window with the first frame built.
    pub fn new(app: A) -> Driver<A> {
        Driver::with_size(app, 400.0, 300.0)
    }

    pub fn with_size(app: A, width: f32, height: f32) -> Driver<A> {
        let theme = Theme {
            motion: 0.0,
            ..Theme::light()
        };
        let mut d = Driver {
            r: Offscreen::new(width, height, 1.0).unwrap(),
            ctx: Context::new(theme),
            app,
        };
        d.frame();
        d
    }

    pub fn frame(&mut self) -> FrameOutput {
        self.ctx.frame(&mut self.r, &mut self.app)
    }

    pub fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    pub fn node(&self, role: Role, label: &str) -> Node {
        self.find(role, label).1
    }

    pub fn id(&self, role: Role, label: &str) -> NodeId {
        self.find(role, label).0
    }

    fn find(&self, role: Role, label: &str) -> (NodeId, Node) {
        let found =
            (self.nodes().into_iter()).find(|(_, n)| n.role() == role && n.label() == Some(label));
        found.unwrap_or_else(|| panic!("no {role:?} {label}"))
    }

    pub fn first(&self, role: Role) -> Node {
        let found = self.nodes().into_iter().find(|(_, n)| n.role() == role);
        found.unwrap_or_else(|| panic!("no {role:?}")).1
    }

    /// The last such node: popups are declared later, on top.
    pub fn last(&self, role: Role) -> Node {
        let found = self.nodes().into_iter().rfind(|(_, n)| n.role() == role);
        found.unwrap_or_else(|| panic!("no {role:?}")).1
    }

    pub fn click_at(&mut self, at: (f32, f32)) {
        self.ctx.input.pointer = Some(at);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frame();
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frame();
    }

    pub fn click_node(&mut self, node: &Node) {
        self.click_at(center(node));
    }

    pub fn click(&mut self, role: Role, label: &str) {
        let node = self.node(role, label);
        self.click_node(&node);
    }

    pub fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frame();
    }

    pub fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frame();
    }
}

pub fn center(node: &Node) -> (f32, f32) {
    let b = node.bounds().unwrap();
    (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}
