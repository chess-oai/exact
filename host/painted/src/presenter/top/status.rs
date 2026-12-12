//! Status items (LLP 1133.025 D4) on a host that places them outside the
//! window: Windows' notification area. The host reads each
//! `-exact-menu="status"` button as a [`StatusItem`], draws its icon from
//! the button's image ([`Presenter::status_icon`]), and on a click presses
//! the button or opens its menu.
//!
//! The menu is the button's `popovertarget`, read as any menu popover is,
//! and painted as the window's MenuFlyout (LLP 1115.004 D10.1), but in a
//! window the host makes for it at the pointer, since the page's window may
//! be hidden: the surface is open as ever (one at a time, the page inert,
//! a row's choice pressing the row), only placed nowhere in the page. The
//! host paints it from [`Presenter::status_menu_pixels`] and hands back its
//! pointer and keys in the menu's own points. When the host asks, the menu
//! ends with a separator and Exit (D7), unless the root's
//! `-exact-menu-remove` names `status-quit`; Exit closes the menu and
//! leaves the rest to the host ([`Presenter::take_status_exit`]).
use super::*;

/// The node an Exit row stands for: none of the tree's.
pub const EXIT: ViewId = ViewId::MAX;

/// Which action a host-rendered status menu row triggers (LLP 1133.025 D4,
/// Linux dbusmenu): a generation-checked node key or the host's Quit row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusMenuAction {
    /// A live button's `(NodeKey::index, NodeKey::generation)`.
    Node(u32, u32),
    /// The host-appended Quit/Exit row (absent when `-exact-menu-remove` names `status-quit`).
    Quit,
}

/// One entry in a host-rendered status menu tree (LLP 1133.025 D4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusMenuEntry {
    /// A selectable item or submenu opener.
    Item {
        /// Stable generation-checked action identity.
        action: StatusMenuAction,
        /// The item's label.
        label: String,
        /// Whether the item is enabled.
        enabled: bool,
        /// Whether the item carries a check state.
        checkable: bool,
        /// Whether a checkable item is checked.
        checked: bool,
        /// Submenu entries when this row opens another menu popover.
        children: Vec<StatusMenuEntry>,
    },
    /// A menu separator.
    Separator,
    /// A section heading from a `role="group"` container.
    Header(String),
}

/// The status menu open or opening: its popover, the room its host's window
/// has (the work area, points), and whether it ends with Exit.
#[derive(Clone)]
pub(super) struct Menu {
    root: NodeKey,
    pub(super) room: (f32, f32),
    exit: bool,
    pub(super) parents: Vec<(NodeKey, ViewId)>,
}

/// A `-exact-menu="status"` button as its host places it.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusItem {
    /// The button.
    pub node: ViewId,
    /// What keeps the item's place across launches and updates, as the
    /// Mac's `autosaveName`: its `id`, else its `testId`; `None` with
    /// neither.
    pub name: Option<String>,
    /// Its `aria-label`, else its text: the item's tooltip.
    pub label: String,
    /// `disabled`: dimmed, with no press and no menu.
    pub disabled: bool,
    /// It has a `press`.
    pub press: bool,
    /// Its `popovertarget` names a menu-shaped popover.
    pub menu: bool,
    /// The `img` or `svg` its image is drawn from.
    pub image: Option<ViewId>,
}

/// The status menu as its host's window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusMenu {
    /// The root menu's accessible name.
    pub label: String,
    /// Names this opening.
    pub serial: u32,
    /// Moves on whenever its picture changes.
    pub revision: u32,
    /// Its size, points.
    pub size: (f32, f32),
}

impl<D: DataSource> Presenter<D> {
    /// This host places status items: each status button leaves the page.
    pub fn place_status_items(&mut self) {
        if let Err(error) = self.host.place_status_items() {
            self.host.log(error);
        }
        self.dirty = true;
    }

    /// The status items as the tree now stands, in tree order.
    pub fn status_items(&self) -> Vec<StatusItem> {
        let kernel = self.host.kernel();
        let runner = self.host.runner();
        let items = exact_runner::desktop::buttons(runner, "status").into_iter();
        items
            .filter_map(|id| {
                let node = kernel.node(id)?;
                let name = [PropId::Id, PropId::TestId]
                    .into_iter()
                    .find_map(|prop| node.props.str(prop).filter(|s| !s.is_empty()))
                    .map(str::to_owned);
                Some(StatusItem {
                    node: id,
                    name,
                    label: exact_runner::desktop::label(kernel, id),
                    disabled: node.props.bool(PropId::Disabled) == Some(true),
                    press: runner.handlers_of(id).contains(&EventKind::Press),
                    menu: self.status_popover(id).is_some(),
                    image: exact_runner::desktop::image_node(kernel, id),
                })
            })
            .collect()
    }

    /// The menu-shaped popover status button `id`'s `popovertarget` names.
    fn status_popover(&self, id: ViewId) -> Option<NodeKey> {
        let kernel = self.host.kernel();
        let name = kernel.node(id)?.props.str(PropId::Popovertarget)?;
        let key = self.element(name).filter(|_| !name.is_empty())?;
        let pop = kernel.node_by_key(key)?.id;
        matches!(
            self.surface_shape(pop, SurfaceOpen::Status),
            Some(Plan::Menu { .. })
        )
        .then_some(key)
    }

    /// Whether the root's `-exact-menu-remove` names `status-quit`.
    fn status_quit_removed(&self) -> bool {
        let kernel = self.host.kernel();
        let root = self
            .host
            .runner()
            .roots()
            .first()
            .and_then(|id| kernel.node(*id));
        root.and_then(|n| n.props.str(PropId::MenuRemove))
            .is_some_and(|list| list.split_whitespace().any(|id| id == "status-quit"))
    }

    /// A status menu ends with Exit when its host asked for it.
    pub(super) fn with_exit(&self, pop: ViewId, plan: Option<Plan>) -> Option<Plan> {
        let status = self.top.status.as_ref().filter(|s| s.exit);
        let root = status.and_then(|s| self.host.kernel().node_by_key(s.root));
        match plan {
            Some(Plan::Menu {
                mut entries,
                surface,
            }) if root.is_some_and(|n| n.id == pop) => {
                if !entries.is_empty() {
                    entries.push(Entry::Separator);
                }
                entries.push(Entry::Item(Row {
                    node: EXIT,
                    title: "Exit".into(),
                    menu_label: None,
                    subtitle: None,
                    direction: exact_kernel::Direction::Ltr,
                    symbol: None,
                    symbol_direction: exact_kernel::Direction::Ltr,
                    destructive: false,
                    enabled: true,
                    cancel: false,
                    checked: false,
                    checkable: false,
                    opens: None,
                }));
                Some(Plan::Menu { entries, surface })
            }
            plan => plan,
        }
    }

    /// Status button `id`'s own `press`, as a pointer (`pointer`) or keyboard selection runs it.
    pub fn status_press(&mut self, id: ViewId, now_ms: f64, pointer: bool) {
        let s = pointer.then_some(((0., 0.), (1, "")));
        self.with_press(s, |p| p.dispatch_press(id, now_ms, pointer));
    }

    /// Open status button `id`'s menu in its host's window, whose screen
    /// has `room` (points) for it, ending with Exit when `exit` (D7).
    /// Opened from the keyboard, its first row takes the focus, as WinUI's
    /// MenuFlyout gives it. Whether it opened.
    pub fn open_status_menu(
        &mut self,
        id: ViewId,
        room: (f32, f32),
        exit: bool,
        keyboard: bool,
        now_ms: f64,
    ) -> bool {
        let Some(root) = self.status_popover(id) else {
            return false;
        };
        let exit = exit && !self.status_quit_removed();
        self.top.status = Some(Menu {
            root,
            room,
            exit,
            parents: Vec::new(),
        });
        let name = self.name_of(root);
        self.present(Some(root), &name, None, None, SurfaceOpen::Status, now_ms);
        let opened = self.top.open.as_ref().is_some_and(|open| open.detached);
        if !opened {
            self.top.status = None;
        } else if keyboard {
            self.surface_step(false);
        }
        opened
    }

    /// The status menu, if one is open, read again from the tree as it now
    /// stands (a checkbox row's state, a row gone).
    pub fn status_menu(&mut self) -> Option<StatusMenu> {
        self.top.open.as_ref().filter(|open| open.detached)?;
        self.sync_surface();
        let open = self.top.open.as_ref().filter(|open| open.detached)?;
        Some(StatusMenu {
            label: self
                .top
                .status
                .as_ref()
                .and_then(|status| self.host.kernel().node_by_key(status.root))
                .and_then(|node| self.access_label(&node))
                .unwrap_or_default(),
            serial: open.serial,
            revision: open.revision,
            size: open.layout.size,
        })
    }

    /// The status menu's picture at `scale` device pixels a point.
    pub fn status_menu_pixels(&mut self, scale: f32) -> Option<Result<Pixmap, String>> {
        let open = self.top.open.as_ref().filter(|open| open.detached)?;
        let mut raster = Raster::new();
        raster.page([0; 4]);
        raster.begin(open.layout.size.0, open.layout.size.1, scale);
        let feedback = look::Feedback {
            pressed: open.pressed.map(|p| p.0),
            focused: open.focused,
            hovered: open.hovered,
            ripple: None,
        };
        open.layout
            .paint(&mut raster, &mut self.text.borrow_mut(), feedback);
        Some(raster.finish())
    }

    /// A pointer in the status menu's window (0 down, 1 up, 2 move), at the
    /// menu's own points.
    pub fn status_menu_pointer(&mut self, phase: i32, x: f32, y: f32, now_ms: f64) {
        self.advance_overdue(now_ms);
        if self.top.open.as_ref().is_some_and(|open| open.detached) {
            self.with_pointer(PointerKind::Mouse, |p| {
                p.menu_pointer(phase, (x, y), (phase == 0).then_some((1, "")), now_ms);
            });
        }
    }

    /// The pointer left the status menu's window.
    pub fn status_menu_left(&mut self) {
        self.overlay_pointer_cancel();
    }

    /// The wheel over the status menu's window, points down.
    pub fn status_menu_wheel(&mut self, delta: f32) {
        if self.top.open.as_ref().is_some_and(|open| open.detached) {
            self.overlay_scroll(delta);
        }
    }

    /// A key in the status menu's window, by `KeyboardEvent.key`'s name.
    pub fn status_menu_key(&mut self, name: &str, now_ms: f64) {
        self.advance_overdue(now_ms);
        if !self.top.open.as_ref().is_some_and(|open| open.detached) {
            return;
        }
        if matches!(name, "ArrowLeft" | "Escape") {
            let parent = self.top.status.as_ref().and_then(|s| s.parents.last());
            if let Some((_, from)) = parent.copied() {
                self.collapse_status_menu(from, now_ms);
                return;
            }
        }
        self.surface_key(name, now_ms);
    }

    /// Collapse an expanded status-menu item, restoring its menu and focus.
    pub fn collapse_status_menu(&mut self, from: ViewId, now_ms: f64) -> bool {
        let Some(mut status) = self.top.status.clone() else {
            return false;
        };
        let Some(index) = status.parents.iter().rposition(|(_, id)| *id == from) else {
            return false;
        };
        let parent = status.parents[index].0;
        status.parents.truncate(index);
        self.close_surface(now_ms);
        if self.host.kernel().node_by_key(parent).is_some() {
            self.top.status = Some(status);
            let name = self.name_of(parent);
            self.present(Some(parent), &name, None, None, SurfaceOpen::Status, now_ms);
            self.surface_focus(from, true);
        }
        true
    }

    /// Expanded ancestors whose providers survive the replacement flyout.
    pub(in crate::presenter) fn status_menu_ancestors(&self) -> Vec<Row> {
        let Some(status) = &self.top.status else {
            return Vec::new();
        };
        status
            .parents
            .iter()
            .filter_map(|(menu, view)| {
                let menu = self.host.kernel().node_by_key(*menu)?;
                let plan = self.surface_plan(menu.id, SurfaceOpen::Status)?;
                let row = plan.rows().find(|row| row.node == *view).cloned();
                row
            })
            .collect()
    }

    /// The status menu's window lost the person (a click outside, another
    /// window activated): the menu closes, running nothing.
    pub fn dismiss_status_menu(&mut self, now_ms: f64) {
        if self.top.open.as_ref().is_some_and(|open| open.detached) {
            self.dismiss_shape_surface(now_ms);
        }
    }

    /// Whether the person chose Exit since the last call.
    pub fn take_status_exit(&mut self) -> bool {
        std::mem::take(&mut self.top.exited)
    }

    /// Structured menu tree for status button `id`, for hosts whose panel renders
    /// the menu natively (Linux `com.canonical.dbusmenu`, LLP 1133.025 D4).
    /// Reads the same `Plan::Menu` shape as the painted flyout without opening a
    /// detached modal surface, so the main window never goes inert. Appends a
    /// separator and `quit_label` unless `-exact-menu-remove` names `status-quit`.
    pub fn status_menu_tree(
        &self,
        id: ViewId,
        quit_label: Option<&str>,
    ) -> Option<Vec<StatusMenuEntry>> {
        let root = self.status_popover(id)?;
        let mut visited = Vec::new();
        let mut entries = self.collect_status_menu(root, &mut visited, 0)?;
        if let Some(label) = quit_label.filter(|_| !self.status_quit_removed()) {
            if !entries.is_empty() {
                entries.push(StatusMenuEntry::Separator);
            }
            entries.push(StatusMenuEntry::Item {
                action: StatusMenuAction::Quit,
                label: label.to_owned(),
                enabled: true,
                checkable: false,
                checked: false,
                children: Vec::new(),
            });
        }
        Some(entries)
    }

    fn collect_status_menu(
        &self,
        pop_key: NodeKey,
        visited: &mut Vec<NodeKey>,
        depth: usize,
    ) -> Option<Vec<StatusMenuEntry>> {
        const MAX_DEPTH: usize = 8;
        if depth >= MAX_DEPTH || visited.contains(&pop_key) {
            return None;
        }
        let kernel = self.host.kernel();
        let pop = kernel.node_by_key(pop_key)?.id;
        let Some(Plan::Menu { entries, .. }) = self.surface_shape(pop, SurfaceOpen::Status) else {
            return None;
        };
        visited.push(pop_key);
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            match entry {
                Entry::Separator => out.push(StatusMenuEntry::Separator),
                Entry::Header(title, _, _) => out.push(StatusMenuEntry::Header(title)),
                Entry::Item(row) => {
                    let Some(node) = kernel.node(row.node) else {
                        continue;
                    };
                    let children = row
                        .opens
                        .and_then(|opens| {
                            self.collect_status_menu(opens.target, visited, depth + 1)
                        })
                        .unwrap_or_default();
                    out.push(StatusMenuEntry::Item {
                        action: StatusMenuAction::Node(node.key.index, node.key.generation),
                        label: row.menu_name(),
                        enabled: row.enabled,
                        checkable: row.checkable,
                        checked: row.checked,
                        children,
                    });
                }
            }
        }
        visited.pop();
        Some(out)
    }

    /// Invoke one action from status button `item`'s structured menu tree,
    /// revalidating that the action is live and enabled before dispatching.
    pub fn status_menu_invoke(
        &mut self,
        item: ViewId,
        action: StatusMenuAction,
        now_ms: f64,
    ) -> bool {
        match action {
            StatusMenuAction::Quit => {
                if self.status_popover(item).is_none() || self.status_quit_removed() {
                    return false;
                }
                self.top.exited = true;
                true
            }
            StatusMenuAction::Node(index, generation) => {
                let Some(tree) = self.status_menu_tree(item, None) else {
                    return false;
                };
                if !tree_has_enabled_leaf(&tree, action) {
                    return false;
                }
                let key = NodeKey { index, generation };
                let Some(view_id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
                    return false;
                };
                self.press_point = None;
                self.dispatch_press(view_id, now_ms, true);
                true
            }
        }
    }

    /// Keep the status images loading while their buttons are outside the page.
    /// Returns the accepted pictures' identities, so a load replaces the fallback.
    pub fn sync_status_images(&mut self, sizes: &[(ViewId, u32)]) -> Vec<(ViewId, usize)> {
        if sizes.is_empty() && self.images.status_sizes.is_empty() {
            return Vec::new();
        }
        let sizes = sizes.iter().copied().collect();
        if self.images.status_sizes != sizes {
            self.images.status_sizes = sizes;
            self.images.settled = None;
        }
        if let Some(error) = self.sync_images() {
            self.host.log(error);
        }
        self.images
            .status_sizes
            .keys()
            .map(|id| {
                let pixels = self
                    .images
                    .bitmaps
                    .get(id)
                    .map_or(0, |bitmap| std::sync::Arc::as_ptr(bitmap) as usize);
                (*id, pixels)
            })
            .collect()
    }

    /// Status item `image`'s picture (the `img` or `svg` of
    /// [`StatusItem::image`]) for a square of `side` device pixels at `scale`
    /// device pixels a point, on a taskbar `dark` or light. A symbol
    /// (`symbol:`) is drawn in the taskbar's primary text colour, as the
    /// system draws its own glyphs there; an `svg` is drawn as authored, its
    /// `currentColor` and its colours' light and dark forms the taskbar's.
    /// A file-backed `img` uses the shared loader's decoded picture, fitted
    /// inside the icon square. `None` while absent or still loading.
    pub fn status_icon(
        &mut self,
        image: ViewId,
        side: u32,
        scale: f32,
        dark: bool,
    ) -> Option<Result<Pixmap, String>> {
        let kernel = self.host.kernel();
        let node = kernel.node(image)?;
        let css = side as f32 / scale;
        if node.node_type == NodeType::Svg {
            let scene = crate::paint::resolve_with(
                kernel,
                &node,
                (0.0, 0.0, css, css),
                &|id| self.host.presented(id),
                &|id| self.host.presented_path(id),
                &|id| self.host.presented_filter(id),
                dark,
            );
            return Some(crate::paint::Painter::svg_picture(
                self.text.clone(),
                &scene,
                (css, css),
                scale,
                dark,
            ));
        }
        let source = node.props.str(PropId::ImageSource)?;
        let role = match source
            .strip_prefix("symbol:")
            .filter(|_| crate::image::is_symbol(source))
        {
            Some(role) => role,
            None => {
                let bitmap = self.images.bitmaps.get(&image)?;
                let mut icon = Pixmap::new(side, side)?;
                let factor =
                    (side as f32 / bitmap.width() as f32).min(side as f32 / bitmap.height() as f32);
                let x = (side as f32 - bitmap.width() as f32 * factor) / 2.;
                let y = (side as f32 - bitmap.height() as f32 * factor) / 2.;
                icon.draw_pixmap(
                    0,
                    0,
                    bitmap.pixels(),
                    &tiny_skia::PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..Default::default()
                    },
                    tiny_skia::Transform::from_scale(factor, factor).post_translate(x, y),
                    None,
                );
                return Some(Ok(icon));
            }
        };
        // WinUI's TextFillColorPrimary, dark and light.
        let colour = if dark {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 228]
        };
        let mut mask = exact_kernel::StyleMask::of(exact_kernel::StyleId::FontWeight);
        mask.set(exact_kernel::StyleId::Direction);
        let face = node.computed_style(mask);
        Some(crate::paint::Painter::symbol_picture(
            self.text.clone(),
            role,
            &face,
            css,
            scale,
            colour,
        ))
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;

fn tree_has_enabled_leaf(entries: &[StatusMenuEntry], target: StatusMenuAction) -> bool {
    entries.iter().any(|entry| match entry {
        StatusMenuEntry::Item {
            action,
            enabled,
            children,
            ..
        } => {
            if !*enabled {
                return false;
            }
            if *action == target && children.is_empty() {
                return true;
            }
            tree_has_enabled_leaf(children, target)
        }
        StatusMenuEntry::Separator | StatusMenuEntry::Header(_) => false,
    })
}
