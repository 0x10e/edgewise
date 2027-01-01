//! The menu of the right button, as Windows 11 has it: what people need most, what programs made for it add, and the older menu
//! with everything else behind the last entry. What the entries do and are called is up to Windows.
use super::*;
use crate::menu::{Entry, Menu};

/// What belongs here besides what has a place of its own, in this order, with the sign of each.
const KNOWN: [(&str, char); 12] = [
    ("runas", '\u{e7ef}'),
    ("edit", '\u{e70f}'),
    ("print", '\u{e749}'),
    ("undelete", '\u{e845}'),
    ("install", '\u{e896}'),
    ("mount", '\u{e958}'),
    ("burn", '\u{e958}'),
    ("setdesktopwallpaper", '\u{e7f4}'),
    ("rotate90", '\u{e7ad}'),
    ("rotate270", '\u{e80c}'),
    ("eject", '\u{e847}'),
    ("format", '\u{eda2}'),
];
const PINS: [(&str, char); 6] = [
    ("pintohome", '\u{e718}'),
    ("unpinfromhome", '\u{e77a}'),
    ("pintohomefile", '\u{e734}'),
    ("unpinfromhomefile", '\u{e8d9}'),
    ("pintostartscreen", '\u{e840}'),
    ("unpinfromstartscreen", '\u{e77a}'),
];

fn run(m: &Rc<Menu>, e: &Entry, icon: Icon) -> Item<Do> {
    let icon = e.icon.clone().map_or(icon, Icon::Picture);
    if !e.opens() {
        return Item::new(icon, &e.text, Do::Run(m.clone(), e.id)).usable(e.usable);
    }
    let (m, sub) = (m.clone(), e.sub);
    Item::later(icon, &e.text, move || m.inside(sub).iter().map(|e| run(&m, e, Icon::None)).collect()).usable(e.usable)
}

impl Frame {
    /// The right button was pressed in this window of Windows, at this point of the screen, or the key that does the same.
    pub(super) fn context(&self, h: HWND, at: LPARAM) {
        let Some(t) = self.tab() else { return };
        self.hush();
        // From now on Windows has everything at hand.
        let _ = unsafe { KillTimer(Some(self.h), 5) };
        let b = &t.b;
        let p = POINT { x: at.0 as i16 as i32, y: (at.0 >> 16) as i16 as i32 };
        let key = at.0 as i32 == -1;
        let (p, mut all, older) = if is(h, "SHELLDLL_DefView") {
            let some = b.count(true) > 0;
            let Ok(m) = b.menu(some).map(Rc::new) else { return classic(h, at) };
            let corner = || {
                let mut p = b.list().map(|r| POINT { x: r.left + self.px(24.0), y: r.top + self.px(24.0) }).unwrap_or_default();
                let _ = unsafe { ClientToScreen(self.h, &mut p) };
                p
            };
            let p = if key { b.selected_at().unwrap_or_else(corner) } else { p };
            (p, if some { self.for_files(b, m, &b.selected(), b.selected_folder(), false) } else { self.for_ground(b, m) }, Do::Classic(h, at))
        } else {
            let Some(i) = b.in_tree(h, p) else { return };
            let Ok(m) = Menu::for_item(&i, h).map(Rc::new) else { return };
            (p, self.for_files(b, m.clone(), std::slice::from_ref(&i), can(&i, SFGAO_FOLDER).then(|| i.clone()), true), Do::Older(m, p))
        };
        let text = self.words.more(51792).unwrap_or_else(|| self.words.shell(31153, "More options"));
        all.extend([Item::line(), Item::new(Icon::Glyph('\u{e712}'), text, older).keys("Shift+F10")]);
        let chosen = choose(&self.gfx, self.h, &self.look.get(), &all, p.x, p.y).cloned();
        drop(all);
        if let Some(d) = chosen {
            self.carry_out(d);
        }
    }
    /// What programs add that are made for this menu. They are known by a number.
    fn added(&self, m: &Rc<Menu>, all: &mut Vec<Item<Do>>) {
        let more: Vec<_> = m.all.iter().filter(|e| e.verb.starts_with('{')).map(|e| run(m, e, Icon::Glyph('\u{ecaa}'))).collect();
        if !more.is_empty() {
            all.push(Item::line());
            all.extend(more);
        }
    }
    fn for_files(&self, b: &Browser, m: Rc<Menu>, picked: &[IShellItem], folder: Option<IShellItem>, tree: bool) -> Vec<Item<Do>> {
        let (w, g) = (&self.words, Icon::Glyph);
        let has = |v: &str| m.find(v).is_some_and(|e| e.usable);
        let put = |s: Sign, id: u32, or: &str, d: Do, on: bool| Item::new(Icon::Sign(s), bare(&w.frame(id, or)), d).usable(on);
        // What is in the tree is not what is selected, so there it all goes through its menu.
        let by = |v: &str, d: Do| if tree { m.find(v).map_or(Do::Refresh, |e| Do::Run(m.clone(), e.id)) } else { d };
        let mut row = vec![put(Sign::Cut, 50217, "Cut", by("cut", Do::Verb(s!("cut"))), has("cut")), put(Sign::Copy, 50219, "Copy", by("copy", Do::Verb(s!("copy"))), has("copy"))];
        if has("paste") {
            row.extend(m.find("paste").map(|e| put(Sign::Paste, 50218, "Paste", Do::Run(m.clone(), e.id), true)));
        }
        if !tree {
            row.push(put(Sign::Rename, 50220, "Rename", Do::Rename, has("rename")));
        }
        if has("windows.modernshare") {
            row.push(put(Sign::Share, 49928, "Share", by("windows.modernshare", Do::Verb(s!("Windows.ModernShare"))), true));
        }
        row.push(put(Sign::Delete, 50228, "Delete", by("delete", Do::Delete), has("delete")));
        let mut all = vec![Item::row(row), Item::line()];

        if let Some(e) = m.find("open").or_else(|| m.all.first().filter(|e| e.verb.is_empty() && !e.opens())) {
            let icon = if folder.is_some() { g('\u{e838}') } else { picked.first().and_then(small_icon).map_or(Icon::None, Icon::Picture) };
            let d = match &folder {
                Some(f) if tree => Do::Go(f.clone()),
                _ if !tree && b.opens_here() => Do::Open,
                _ => Do::Run(m.clone(), e.id),
            };
            all.push(Item::new(icon, &e.text, d).keys("Enter").usable(e.usable));
        }
        all.extend(m.find("openas").map(|e| run(&m, e, g('\u{e7ac}'))));
        if let Some(f) = &folder {
            all.push(Item::new(g('\u{e8a7}'), w.frame(3014, "Open in new tab"), Do::OpenTab(f.clone())));
            let text = m.find("opennewwindow").map_or_else(|| bare(&w.frame(50232, "Open in new window")).to_string(), |e| e.text.clone());
            all.push(Item::new(g('\u{e78b}'), text, Do::OpenWindow(f.clone())));
        }
        for (v, sign) in KNOWN.iter().chain(&PINS) {
            all.extend(m.find(v).map(|e| run(&m, e, g(*sign))));
        }
        all.extend(m.find("extract").map(|e| run(&m, e, g('\u{e8b7}'))));
        if let Some(text) = w.more(51793).filter(|_| !tree && has("copy") && picked.iter().all(|i| can(i, SFGAO_FILESYSTEM)) && !picked.iter().any(|i| name(i, SIGDN_FILESYSPATH).len() == 3)) {
            all.push(Item::new(g('\u{f012}'), text, Do::Zip));
        }
        all.extend(m.find("copyaspath").map(|e| run(&m, e, g('\u{e62f}')).keys("Ctrl+Shift+C")));
        all.extend(m.find("properties").map(|e| run(&m, e, g('\u{e90f}')).keys("Alt+Enter")));
        if tree {
            // Keys are for what is selected among the files.
            all.iter_mut().for_each(|i| i.keys = "");
        }
        self.added(&m, &mut all);
        all
    }
    fn for_ground(&self, b: &Browser, m: Rc<Menu>) -> Vec<Item<Do>> {
        let (w, g) = (&self.words, Icon::Glyph);
        let called = |v: &str, id: u32, or: &str| m.find(v).map_or_else(|| bare(&w.frame(id, or)).to_string(), |e| e.text.clone());
        let mut all = vec![
            Item::opens(Icon::Sign(Sign::View), called("view", 49935, "View"), self.entries(Hit::View, b)),
            Item::opens(Icon::Sign(Sign::Sort), called("arrange", 49936, "Sort"), self.entries(Hit::Sort, b)),
            Item::new(g('\u{e72c}'), called("refresh", 50221, "Refresh"), Do::Refresh).keys("F5"),
            Item::line(),
        ];
        if let Some(e) = m.find("paste") {
            all.push(Item::new(Icon::Sign(Sign::Paste), &e.text, Do::Run(m.clone(), e.id)).keys("Ctrl+V").usable(e.usable));
        }
        all.extend(m.find("pastelink").filter(|e| e.usable).map(|e| run(&m, e, g('\u{e71b}'))));
        all.push(Item::new(g('\u{e7a7}'), bare(&w.frame(50229, "Undo")), Do::Undo).keys("Ctrl+Z"));
        if m.find("new").is_some() {
            all.push(Item::line());
            all.push(Item::opens(Icon::Sign(Sign::New), called("new", 50200, "New"), self.entries(Hit::New, b)));
        }
        all.extend(m.find("properties").map(|e| run(&m, e, g('\u{e90f}')).keys("Alt+Enter")));
        self.added(&m, &mut all);
        all
    }
}
