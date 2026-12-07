//! The interface: what is on screen, and what a key does to it.
//!
//! Everything that changes a card lives in [`crate::model`]. What is here is selection, layout and
//! the questions worth asking twice, so the rules can be tested without a terminal and the drawing
//! can be read without the rules in the way.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui_image::StatefulImage;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::model::Card;

/// What the interface is waiting for.
pub enum Mode {
    /// Browsing, which is every key doing what it says.
    Browsing,
    /// Waiting on an answer to something that cannot be undone.
    Confirming(Confirm),
}

/// A question, and what it is holding back.
pub struct Confirm {
    /// What is being asked.
    pub question: String,
    /// What the person answering should know before they do.
    pub warning: Option<String>,
    /// What happens on yes.
    pub pending: Pending,
    /// Which button is under the cursor. Yes leads: the question is only asked because a key was
    /// pressed asking for the thing, so the answer it opens on is the one that was just asked for.
    pub yes: bool,
}

impl Confirm {
    /// A question, waiting on its answer with Yes under the cursor.
    fn new(question: String, warning: Option<String>, pending: Pending) -> Self {
        Self { question, warning, pending, yes: true }
    }

    /// The same, opening on No.
    ///
    /// For the one question whose default answer is not its safe one: everywhere else the thing
    /// being asked about is the thing just asked for, and losing unwritten work is not that.
    fn cautious(question: String, warning: Option<String>, pending: Pending) -> Self {
        Self { yes: false, ..Self::new(question, warning, pending) }
    }
}

/// An action held back until it is confirmed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pending {
    /// Delete the selected save from the focused card.
    Delete,
    /// Write the focused card back over the file it came from.
    Write,
    /// Copy the selected save onto the other card, over one already there.
    CopyOver,
    /// Empty the focused card, as formatting it on a console does.
    Format,
    /// Leave, abandoning whatever has not been written.
    Quit,
}

/// The whole of the interface's state.
pub struct App {
    /// The open cards, at most two, so a save has somewhere to go.
    pub cards: Vec<Card>,
    /// Which card the keys act on.
    pub focus: usize,
    /// Which save is selected, one per card so switching does not lose the place.
    selection: Vec<ListState>,
    /// What is being waited for.
    pub mode: Mode,
    /// What just happened, shown until something else happens. Never swallows a key.
    pub status: Option<String>,
    /// Whether to leave.
    pub done: bool,
    /// How the terminal draws pictures, decided once at startup.
    picker: Picker,
    /// The decoded icon for what is showing, keyed by card, save and frame.
    /// The decoded icon for what is showing, keyed by card, save and frame, with how wide it is
    /// drawn in pixels.
    icon: Option<(usize, usize, usize, StatefulProtocol, u32)>,
    /// Which frame of the selected save's icon is showing.
    frame: usize,
    /// When it started showing, which is what the next one waits on.
    shown_at: Instant,
}

impl App {
    /// Opens the interface over the given cards.
    #[must_use]
    pub fn new(cards: Vec<Card>, picker: Picker) -> Self {
        let selection = cards
            .iter()
            .map(|card| {
                let mut state = ListState::default();
                if !card.entries().is_empty() {
                    state.select(Some(0));
                }
                state
            })
            .collect();
        Self {
            cards,
            focus: 0,
            selection,
            mode: Mode::Browsing,
            status: None,
            done: false,
            picker,
            icon: None,
            frame: 0,
            shown_at: Instant::now(),
        }
    }

    /// The card the keys act on.
    fn card(&self) -> &Card {
        &self.cards[self.focus]
    }

    /// Which save is selected on the focused card.
    fn selected(&self) -> Option<usize> {
        self.selection[self.focus].selected()
    }

    /// Whether anything is waiting to be written.
    #[must_use]
    pub fn unwritten(&self) -> bool {
        self.cards.iter().any(Card::dirty)
    }

    /// Moves the selection, clamped to what is there.
    pub fn step(&mut self, delta: isize) {
        let count = self.card().entries().len();
        if count == 0 {
            self.selection[self.focus].select(None);
            return;
        }
        let state = &mut self.selection[self.focus];
        let at = state.selected().unwrap_or(0).saturating_add_signed(delta);
        state.select(Some(at.min(count - 1)));
        self.rewind();
    }

    /// Moves focus to the other card, where there is one.
    pub fn switch(&mut self) {
        if self.cards.len() > 1 {
            self.focus = (self.focus + 1) % self.cards.len();
            self.rewind();
        }
    }

    /// Starts the selected save's icon again from its first frame.
    fn rewind(&mut self) {
        self.icon = None;
        self.frame = 0;
        self.shown_at = Instant::now();
    }

    /// How long the showing frame has left, or `None` where nothing is animating.
    #[must_use]
    pub fn next_frame_in(&self) -> Option<Duration> {
        let frames = self.showing()?;
        if frames.len() < 2 {
            return None;
        }
        Some(self.hold(&frames).saturating_sub(self.shown_at.elapsed()))
    }

    /// Advances the icon if the showing frame has had its time.
    pub fn tick(&mut self) {
        let Some(frames) = self.showing() else { return };
        if frames.len() < 2 {
            return;
        }
        if self.shown_at.elapsed() >= self.hold(&frames) {
            self.frame = (self.frame + 1) % frames.len();
            self.shown_at = Instant::now();
        }
    }

    /// How long the showing frame asks for, or the default where the format states none.
    fn hold(&self, frames: &[crate::model::IconFrame]) -> Duration {
        let at = self.frame % frames.len();
        Duration::from_millis(frames[at].hold_ms.unwrap_or(DEFAULT_HOLD_MS))
    }

    /// The frames of the selected save's icon.
    fn showing(&self) -> Option<Vec<crate::model::IconFrame>> {
        let index = self.selection[self.focus].selected()?;
        let mut entries = self.cards[self.focus].entries();
        (index < entries.len()).then(|| std::mem::take(&mut entries[index].icon))
    }

    /// Asks before deleting, because nothing here is undoable once written.
    pub fn ask_delete(&mut self) {
        let Some(index) = self.selected() else { return };
        let entries = self.card().entries();
        let Some(entry) = entries.get(index) else { return };
        self.mode = Mode::Confirming(Confirm::new(
            format!("Delete {}?", entry.title),
            Some(format!("{} blocks are freed. Nothing is written until you press w.", entry.blocks)),
            Pending::Delete,
        ));
    }

    /// Asks before formatting, which takes every save on the card with it.
    pub fn ask_format(&mut self) {
        let card = self.card();
        let name = card.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let erased = match card.entries().len() {
            0 => "There is nothing on it to lose.".to_owned(),
            1 => "The one save on it is erased.".to_owned(),
            saves => format!("All {saves} saves on it are erased."),
        };
        self.mode = Mode::Confirming(Confirm::new(
            format!("Format {name}?"),
            Some(format!("{erased} Nothing is written until you press w.")),
            Pending::Format,
        ));
    }

    /// Asks before writing, since writing is what makes an edit real.
    pub fn ask_write(&mut self) {
        if !self.card().dirty() {
            let elsewhere: Vec<String> = self
                .cards
                .iter()
                .enumerate()
                .filter(|(at, card)| *at != self.focus && card.dirty())
                .map(|(_, card)| card.path.file_name().unwrap_or_default().to_string_lossy().into_owned())
                .collect();
            self.status = Some(if elsewhere.is_empty() {
                "nothing to write".into()
            } else {
                format!("nothing to write here — {} has the changes", elsewhere.join(", "))
            });
            return;
        }
        // A card started here has no file to replace, and saying it does would be wrong in the
        // other direction: it would read as though something were about to be lost.
        let (question, warning) = if self.card().is_new() {
            (
                format!("Create {}?", self.card().path.display()),
                format!("A new {} is written there.", self.card().format.label()),
            )
        } else {
            (
                format!("Write over {}?", self.card().path.display()),
                "The file is replaced by what is listed here.".to_owned(),
            )
        };
        self.mode = Mode::Confirming(Confirm::new(question, Some(warning), Pending::Write));
    }

    /// Asks before leaving with work in hand.
    pub fn ask_quit(&mut self) {
        if !self.unwritten() {
            self.done = true;
            return;
        }
        let cards: Vec<String> = self
            .cards
            .iter()
            .filter(|card| card.dirty())
            .map(|card| card.path.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        self.mode = Mode::Confirming(Confirm::cautious(
            "Quit without writing?".into(),
            Some(format!("{} has changes that will be lost.", cards.join(", "))),
            Pending::Quit,
        ));
    }

    /// Copies the selected save onto the other card.
    ///
    /// Asks only where it would land on top of a save already there. Adding one is not a question:
    /// it takes space and nothing else, and a copy that will not fit is refused with the numbers.
    pub fn copy(&mut self) {
        if self.cards.len() < 2 {
            self.status = Some("open a second card to copy onto".into());
            return;
        }
        let Some(index) = self.selected() else { return };
        let entries = self.card().entries();
        let Some(entry) = entries.get(index) else { return };

        let other = (self.focus + 1) % self.cards.len();
        if self.cards[other].entries().iter().any(|there| there.title == entry.title) {
            let title = entry.title.clone();
            self.mode = Mode::Confirming(Confirm::new(
                format!("{title} is already on the other card. Copy anyway?"),
                Some("You will have two saves under one name.".into()),
                Pending::CopyOver,
            ));
            return;
        }
        self.do_copy();
    }

    /// Carries the copy out, whether or not it was asked about.
    fn do_copy(&mut self) {
        let Some(index) = self.selected() else { return };
        let (from, to) = (self.focus, (self.focus + 1) % self.cards.len());
        let (left, right) = self.cards.split_at_mut(from.max(to));
        let (source, target) =
            if from < to { (&left[from], &mut right[0]) } else { (&right[0], &mut left[to]) };
        match target.copy_from(source, index) {
            Ok(()) => {
                // Follow the save to where it landed. Leaving the focus behind is how `w` ends up
                // writing the card that did not change, and reporting that there was nothing to.
                self.focus = to;
                self.rewind();
                self.step(0);
                self.status = Some("copied; press w to write it".into());
            }
            Err(error) => self.status = Some(error.to_string()),
        }
    }

    /// What a key does, which is all of it, so the loop around this is only a pump.
    ///
    /// Keeping it here rather than in the event loop is what lets a test press keys: the bug that
    /// prompted the move was one no test could reach, because the only thing that knew what Enter
    /// meant was a `match` inside a function that needed a terminal.
    pub fn on_key(&mut self, key: KeyCode) {
        // A question is answered by pressing a button, and nothing else reaches past it.
        if matches!(self.mode, Mode::Confirming(_)) {
            match key {
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => self.toggle(),
                // The letters move the cursor rather than answering outright, so the key that
                // commits is the same one however you got to the button.
                KeyCode::Char('y' | 'Y') => self.point_at(true),
                KeyCode::Char('n' | 'N') => self.point_at(false),
                KeyCode::Enter | KeyCode::Char(' ') => self.answer(),
                // Escape is the No button, not a third answer.
                KeyCode::Esc => self.dismiss(),
                _ => {}
            }
            return;
        }

        // What was said last stops being news the moment anything else happens, but it never
        // swallows the key that happened: a report is something to read, not something to dismiss.
        self.status = None;
        match key {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => self.ask_quit(),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            // Both directions do the same thing with two cards, and a person reaching for
            // shift-tab is asking for the other one either way.
            KeyCode::Tab | KeyCode::BackTab => self.switch(),
            KeyCode::Char('c') => self.copy(),
            KeyCode::Char('d') => self.ask_delete(),
            KeyCode::Char('f') => self.ask_format(),
            KeyCode::Char('w') => self.ask_write(),
            _ => {}
        }
    }

    /// Moves between the buttons.
    pub fn toggle(&mut self) {
        if let Mode::Confirming(confirm) = &mut self.mode {
            confirm.yes = !confirm.yes;
        }
    }

    /// Puts the cursor on one button outright, which is what y and n do.
    pub fn point_at(&mut self, yes: bool) {
        if let Mode::Confirming(confirm) = &mut self.mode {
            confirm.yes = yes;
        }
    }

    /// Answers with whichever button the cursor is on.
    pub fn answer(&mut self) {
        let Mode::Confirming(confirm) = &self.mode else { return };
        let (yes, pending) = (confirm.yes, confirm.pending);
        if yes {
            self.confirm(pending);
        } else {
            self.dismiss();
        }
    }

    /// Puts a question away without doing what it asked.
    pub fn dismiss(&mut self) {
        self.mode = Mode::Browsing;
        self.status = None;
    }

    /// Carries out what was confirmed.
    pub fn confirm(&mut self, pending: Pending) {
        self.mode = Mode::Browsing;
        match pending {
            Pending::Delete => {
                let Some(index) = self.selected() else { return };
                self.status = Some(match self.cards[self.focus].remove(index) {
                    Ok(()) => {
                        self.rewind();
                        self.step(0);
                        "deleted; press w to write".into()
                    }
                    Err(error) => error.to_string(),
                });
            }
            Pending::Write => {
                self.status = Some(match self.cards[self.focus].save() {
                    Ok(()) => "written".into(),
                    Err(error) => error.to_string(),
                });
            }
            Pending::CopyOver => self.do_copy(),
            Pending::Format => {
                self.status = Some(match self.cards[self.focus].format() {
                    Ok(()) => {
                        self.rewind();
                        self.step(0);
                        "formatted; press w to write it".into()
                    }
                    Err(error) => error.to_string(),
                });
            }
            Pending::Quit => self.done = true,
        }
    }

    /// Draws everything.
    pub fn draw(&mut self, frame: &mut Frame) {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(3)])
            .split(frame.area());
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(rows[0]);

        self.draw_cards(frame, columns[0]);
        self.draw_side(frame, columns[1]);
        self.draw_status(frame, rows[1]);

        if let Mode::Confirming(_) = &self.mode {
            self.draw_modal(frame, frame.area());
        }
    }

    fn draw_cards(&mut self, frame: &mut Frame, area: Rect) {
        let areas = Layout::default()
            .direction(Direction::Vertical)
            .constraints(vec![
                Constraint::Ratio(1, u32::try_from(self.cards.len()).unwrap_or(1));
                self.cards.len()
            ])
            .split(area);

        for (index, area) in areas.iter().enumerate() {
            let card = &self.cards[index];
            let focused = index == self.focus;
            // The marker leads, because a long title is cut from the right and whether a card has
            // unwritten changes is the last thing that should disappear.
            // A card out of an archive cannot be written back, and finding that out at the point
            // of writing is finding out too late, so it is said in the header from the start.
            let title = format!(
                " {}{}{}{}{} · {}/{} free ",
                if focused { "▶ " } else { "  " },
                if card.dirty() { "● " } else { "" },
                if card.archived.is_some() { "[ro] " } else { "" },
                // Nor is a card started here on disk yet, which is worth knowing before quitting.
                if card.is_new() { "[new] " } else { "" },
                card.path.file_name().unwrap_or_default().to_string_lossy(),
                card.free_blocks(),
                card.blocks(),
            );
            let name_width = usize::from(area.width).saturating_sub(2 + BLOCK_COLUMN).max(4);
            let items: Vec<ListItem> = card
                .entries()
                .iter()
                .enumerate()
                .map(|(at, entry)| {
                    ListItem::new(Line::from(vec![
                        Span::styled(fit(&printable(&entry.title), name_width), Style::default().fg(hue(at))),
                        Span::styled(
                            format!("{:>4} blk", entry.blocks),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ]))
                })
                .collect();

            let border = if focused { Color::Cyan } else { Color::DarkGray };
            let list = List::new(items)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(if focused { BorderType::Thick } else { BorderType::Plain })
                        .border_style(Style::default().fg(border))
                        .title(Span::styled(
                            printable(&title).into_owned(),
                            Style::default().fg(border).add_modifier(if focused {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                        )),
                )
                .highlight_style(Style::default().add_modifier(Modifier::REVERSED));
            frame.render_stateful_widget(list, *area, &mut self.selection[index]);
        }
    }

    fn draw_side(&mut self, frame: &mut Frame, area: Rect) {
        // The map takes the rows its blocks need rather than a fixed few: a PlayStation card has
        // sixteen and fits on one line, an N64 pak has a hundred and twenty-three and does not.
        // Capped so it cannot crowd out the save it is describing.
        let across = usize::from(area.width.saturating_sub(2)).max(1);
        let blocks = usize::try_from(self.card().blocks()).unwrap_or(usize::MAX);
        // As many rows as one cell per block would take, up to what can be spared: past that the
        // map scales, and the extra rows buy resolution rather than being wasted.
        let wanted = u16::try_from(blocks.div_ceil(across)).unwrap_or(u16::MAX).saturating_add(2);
        let cap = area.height.saturating_sub(MAP_LEAVES).max(3);
        let map = wanted.clamp(3, cap.max(3));

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(map), Constraint::Min(0)])
            .split(area);
        self.draw_map(frame, rows[0]);
        self.draw_detail(frame, rows[1]);
    }

    /// The focused card's blocks, coloured by what occupies them.
    ///
    /// One cell per block where they fit. Where they do not — a PS2 card has eight thousand — a
    /// cell stands for several, and a cell holding any of the selected save is drawn as that save
    /// rather than as whatever else shares it, so a one-block save stays findable on a card that
    /// holds thousands. A bar would be less work and would lose exactly that.
    ///
    /// The order is the directory's rather than the card's physical layout: a save's blocks are
    /// not recorded once it is read, and packing them in listed order is what writing the card
    /// back does anyway. What it costs is the cells on screen, not the blocks: see [`block_map`].
    fn draw_map(&self, frame: &mut Frame, area: Rect) {
        let card = self.card();
        let sizes: Vec<u64> = card.entries().iter().map(|entry| entry.blocks).collect();

        let block = Block::default().borders(Borders::ALL);
        let inner = block.inner(area);
        let room = usize::from(inner.width) * usize::from(inner.height);
        let selected = self.selected();
        let (per_cell, owners) = block_map(&sizes, card.blocks(), room, selected);

        let title = if per_cell == 1 {
            format!(" {} of {} blocks used ", card.used_blocks(), card.blocks())
        } else {
            format!(" {} of {} blocks · {per_cell} a cell ", card.used_blocks(), card.blocks())
        };
        frame.render_widget(block.title(title), area);

        let cells: Vec<Span> = owners
            .iter()
            .map(|owner| match *owner {
                Some(at) if Some(at) == selected => {
                    Span::styled("█", Style::default().fg(hue(at)).add_modifier(Modifier::BOLD))
                }
                Some(at) => Span::styled("▓", Style::default().fg(hue(at))),
                None => Span::styled("·", Style::default().fg(Color::DarkGray)),
            })
            .collect();

        let width = usize::from(inner.width).max(1);
        let lines: Vec<Line> = cells.chunks(width).map(|row| Line::from(row.to_vec())).collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_detail(&mut self, frame: &mut Frame, area: Rect) {
        let block = Block::default().borders(Borders::ALL).title(" save ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let Some(index) = self.selected() else { return };
        let entries = self.card().entries();
        let Some(entry) = entries.get(index) else { return };

        let showing = if entry.icon.is_empty() { 0 } else { self.frame % entry.icon.len() };
        if self.icon.as_ref().map(|(card, save, at, ..)| (*card, *save, *at))
            != Some((self.focus, index, showing))
        {
            self.icon = entry
                .icon
                .get(showing)
                .and_then(|icon| Some((image::load_from_memory(&icon.png).ok()?, icon.aspect)))
                .map(|(small, aspect)| {
                    let big = blow_up(&small, aspect);
                    let width = big.width();
                    (self.focus, index, showing, self.picker.new_resize_protocol(big), width)
                });
        }

        let (cell_width, cell_height) = self.picker.font_size();
        let picture = if self.icon.is_some() {
            ICON_PIXELS.div_ceil(cell_height.max(1)).min(inner.height.saturating_sub(4))
        } else {
            0
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(picture), Constraint::Min(0)])
            .split(inner);
        if let Some((_, _, _, protocol, width)) = self.icon.as_mut() {
            let width = u16::try_from(*width).unwrap_or(u16::MAX);
            let area = Rect { width: width.div_ceil(cell_width.max(1)).min(inner.width), ..rows[0] };
            frame.render_stateful_widget(StatefulImage::default(), area, protocol);
        }

        let mut lines = vec![Line::styled(
            printable(&entry.title).into_owned(),
            Style::default().fg(hue(index)).add_modifier(Modifier::BOLD),
        )];
        if let Some(detail) = &entry.detail {
            lines.push(Line::styled(printable(detail).into_owned(), Style::default().fg(Color::Gray)));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(format!("{} blocks", entry.blocks), Style::default().fg(Color::DarkGray)));
        if entry.icon.len() > 1 {
            lines.push(Line::styled(
                format!("{} icon frames", entry.icon.len()),
                Style::default().fg(Color::DarkGray),
            ));
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), rows[1]);
    }

    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        let keys = "↑↓ select   ⇥ card   c copy   d delete   f format   w write   q quit";
        let (text, style) = match &self.status {
            Some(said) => (printable(said).into_owned(), Style::default().fg(Color::Cyan)),
            None => (keys.to_owned(), Style::default().fg(Color::DarkGray)),
        };
        frame.render_widget(
            Paragraph::new(text).style(style).block(Block::default().borders(Borders::ALL)),
            area,
        );
    }

    /// The question, over the top of everything, because it is the only thing that takes a key.
    ///
    /// Sized to what it holds rather than to a number picked by eye: a question wraps to however
    /// many lines the path in it needs, and a box built to fit the short ones puts the buttons
    /// past its own bottom edge on the long ones. The buttons also get a row of their own below
    /// the text, so the thing that has to be reachable is not what runs out of room first.
    fn draw_modal(&self, frame: &mut Frame, area: Rect) {
        let Mode::Confirming(confirm) = &self.mode else { return };

        let width = area.width.saturating_sub(8).clamp(24, 68);
        let text_width = usize::from(width).saturating_sub(4);

        let mut body = vec![Line::from("")];
        for line in wrap(&printable(&confirm.question), text_width) {
            body.push(Line::from(line));
        }
        if let Some(warning) = &confirm.warning {
            body.push(Line::from(""));
            for line in wrap(&printable(warning), text_width) {
                body.push(Line::styled(line, Style::default().fg(Color::Yellow)));
            }
        }
        body.push(Line::from(""));

        // Two borders, the text, and one row for the buttons.
        let wanted = u16::try_from(body.len()).unwrap_or(u16::MAX).saturating_add(3);
        let height = wanted.min(area.height);
        let box_area = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };

        frame.render_widget(Clear, box_area);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Double)
            .border_style(Style::default().fg(Color::Yellow));
        let inner = block.inner(box_area);
        frame.render_widget(block, box_area);

        // The buttons take their row first, so a question too tall for the screen loses text
        // rather than losing the only way to answer it.
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1)])
            .split(inner);
        frame.render_widget(Paragraph::new(body).alignment(Alignment::Center), rows[0]);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                button(" Yes ", confirm.yes),
                Span::raw("   "),
                button(" No ", !confirm.yes),
            ]))
            .alignment(Alignment::Center),
            rows[1],
        );
    }
}

/// Breaks text to a column width, on a space where it can and mid-word where it must.
///
/// Counted in terminal cells rather than characters, so a full-width title wraps where it looks
/// like it should. A word longer than the width — which a path with no spaces in it is — is cut
/// rather than allowed to run past the edge.
fn wrap(text: &str, columns: usize) -> Vec<String> {
    use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

    let columns = columns.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        // A space is only needed where something is already on the line.
        let joined = usize::from(!line.is_empty()) + word.width();
        if !line.is_empty() && line.width() + joined > columns {
            lines.push(std::mem::take(&mut line));
        }
        if word.width() > columns {
            // Nothing to break on, so it goes in chunks of whatever fits.
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let mut chunk = String::new();
            for character in word.chars() {
                if chunk.width() + character.width().unwrap_or(0) > columns {
                    lines.push(std::mem::take(&mut chunk));
                }
                chunk.push(character);
            }
            line = chunk;
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// How large a save's picture is drawn, on its longest side in pixels.
///
/// Blowing it up is a display choice and not a change to the picture. What `x.1sav.icon` carries
/// is what the card holds, at the size the console stored it; this is only how large it is shown.
const ICON_PIXELS: u16 = 128;

/// How much room the map leaves for the save it is describing, whatever it would rather take.
const MAP_LEAVES: u16 = 8;

/// What the block count column takes, which the name gets what is left of.
const BLOCK_COLUMN: usize = 8;

/// How long a frame shows where the format keeps no timing of its own.
const DEFAULT_HOLD_MS: u64 = 250;

/// One of the modal's buttons, filled in where the cursor is on it.
fn button(label: &str, under_cursor: bool) -> Span<'_> {
    let style = if under_cursor {
        Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Gray)
    };
    Span::styled(label, style)
}

/// The colour a save is drawn in, so its name and its blocks are recognisably the same save.
fn hue(index: usize) -> Color {
    const WHEEL: [Color; 6] =
        [Color::Cyan, Color::Green, Color::Magenta, Color::Yellow, Color::Blue, Color::LightRed];
    WHEEL[index % WHEEL.len()]
}

/// Scales a console icon up to something a person can see, by a whole number of pixels.
///
/// A whole number matters: at 8x every source pixel is an 8x8 square, where at 7.5x some are eight
/// wide and some seven, and a 16x16 picture drawn that way looks subtly wrong in a way that reads
/// as a bad decoder rather than as a scaled image. Nearest-neighbour for the same reason.
///
/// Where the icon says the ratio it shows at, it is stretched across to it, as the console's
/// screen stretched it; its height stays what the whole-number scale made it.
fn blow_up(image: &image::DynamicImage, aspect: Option<one_saves::Aspect>) -> image::DynamicImage {
    use image::GenericImageView as _;

    let (width, height) = image.dimensions();
    let longest = width.max(height).max(1);
    let scale = (u32::from(ICON_PIXELS) / longest).max(1);
    let (width, height) = (width * scale, height * scale);
    let width = aspect
        .and_then(|aspect| {
            let stretched = u64::from(height) * aspect.width() / aspect.height();
            u32::try_from(stretched).ok().filter(|&w| w > 0 && w <= 4 * u32::from(ICON_PIXELS))
        })
        .unwrap_or(width);
    if (width, height) == image.dimensions() {
        return image.clone();
    }
    image.resize_exact(width, height, image::imageops::FilterType::Nearest)
}

/// Fits a title to a column count, padding it out to exactly that.
///
/// Counted in the cells a terminal gives each character rather than in characters: a PS2 browser
/// line is full width, where every character takes two, and a column measured by counting them
/// would run to twice its width and push what follows off the screen.
fn fit(text: &str, columns: usize) -> String {
    use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

    let (mut out, mut used) = (String::new(), 0);
    if text.width() <= columns {
        out.push_str(text);
        used = text.width();
    } else {
        for character in text.chars() {
            let width = character.width().unwrap_or(0);
            if used + width > columns.saturating_sub(1) {
                break;
            }
            out.push(character);
            used += width;
        }
        out.push('…');
        used += 1;
    }
    out + &" ".repeat(columns.saturating_sub(used))
}

/// Text out of a file, made safe to put in front of a terminal.
///
/// Everything on screen that a file had a say in goes through this: a save's title and detail, a
/// card's name and path, an archive member's name, an error quoting any of them. A card keeps its
/// titles byte for byte, as it has to in order to be written back, and a PlayStation title is
/// whatever its directory frame decodes to, so `ESC ] 52 ; c ; …` in one is a write to the
/// clipboard the moment it reaches the terminal. Nothing on the way stops it: ratatui appends a
/// character with no width to the cell before it, and the backend prints cells as they are.
///
/// So a C0 control is shown as the picture Unicode keeps for it, `␛` for an escape, and `DEL` as
/// `␡`. What has no picture is shown as `�`: a C1 control, which some terminals act on as they do
/// the escape it abbreviates, and a character that reorders the text after it, which can make a
/// name read as something it is not. Text holding none of them comes back untouched.
#[must_use]
pub fn printable(text: &str) -> Cow<'_, str> {
    fn shown(c: char) -> Option<char> {
        match c {
            '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)),
            '\u{7f}' => Some('\u{2421}'),
            '\u{80}'..='\u{9f}'
            | '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => Some(char::REPLACEMENT_CHARACTER),
            _ => None,
        }
    }

    if !text.chars().any(|c| shown(c).is_some()) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().map(|c| shown(c).unwrap_or(c)).collect())
}

/// What each cell of a card's block map shows, and how many blocks a cell stands for.
///
/// `sizes` are the saves' blocks in the order they are listed, packed from the start of the card;
/// `total` is the card's blocks; `room` is how many cells there are to draw in. A cell that holds
/// any of the selected save shows that save, so a one-block save stays findable among thousands,
/// and otherwise it shows the first save it holds, or nothing where all its blocks are free.
///
/// Worked out a cell at a time from where each save's blocks start and end, rather than by listing
/// the owner of every block and cutting the list into cells. That list was as long as the card
/// says it is, which is the card's say: a PS2 card claiming a hundred million clusters made it a
/// 1.6 GB allocation, every frame. This allocates a cell's worth for each cell and nothing for
/// the blocks, so what bounds it is the screen.
#[must_use]
pub fn block_map(
    sizes: &[u64],
    total: u64,
    room: usize,
    selected: Option<usize>,
) -> (u64, Vec<Option<usize>>) {
    let room_blocks = u64::try_from(room).unwrap_or(u64::MAX);
    let per_cell = if room == 0 { 1 } else { total.div_ceil(room_blocks).max(1) };
    let cells = usize::try_from(total.div_ceil(per_cell)).unwrap_or(usize::MAX).min(room);

    // Where each save's blocks run, cut off where the card ends.
    let mut runs: Vec<(u64, u64, usize)> = Vec::new();
    let mut start = 0u64;
    for (index, &size) in sizes.iter().enumerate() {
        let end = start.saturating_add(size).min(total);
        if end > start {
            runs.push((start, end, index));
        }
        start = end;
    }

    // The cells go forward and so do the runs, so a run behind the cell is never looked at again.
    let mut first = 0;
    let owners = (0..cells)
        .map(|cell| {
            let from = u64::try_from(cell).unwrap_or(u64::MAX).saturating_mul(per_cell);
            let to = from.saturating_add(per_cell).min(total);
            while runs.get(first).is_some_and(|&(_, end, _)| end <= from) {
                first += 1;
            }
            let mut held =
                runs[first..].iter().take_while(|&&(start, _, _)| start < to).map(|&(_, _, at)| at);
            let owner = held.clone().next();
            held.find(|&at| Some(at) == selected).or(owner)
        })
        .collect();
    (per_cell, owners)
}
