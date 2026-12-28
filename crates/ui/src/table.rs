/* =============================================================================================
 * Game lists
 * ---------------------------------------------------------------------------------------------
 * Order, filters, ticks and removal, apart from the window. Rows are positions on screen; games
 * are indexes in the list.
 * =========================================================================================== */

use crate::{Column, Filter, Page, State};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};

/* =============================================================================================
 * Games and views
 * ---------------------------------------------------------------------------------------------
 * Sizes are in GB and only for display.
 * =========================================================================================== */

#[derive(Clone, Default)]
pub struct Game {
    pub key: String,
    pub dir: PathBuf,
    pub path: PathBuf,
    pub locked: bool,
    pub message: String,
    pub name: String,
    pub title_id: String,
    pub size: f32,
    pub format: &'static str,
    pub step: i32,
    pub progress: f32,
    pub state: State,
    pub status: String,
    pub speed: String,
    pub time_left: String,
    pub source: String,
    pub in_queue: bool,
    pub in_library: bool,
    pub on_usb: bool,
    pub thumb: slint::Image,
    pub case: slint::Image,
}

#[derive(Clone, Copy, Default)]
struct View {
    filter: Filter,
    sort: Option<(Column, bool)>,
    current: Option<usize>,
    anchor: Option<usize>,
}

#[derive(Default)]
pub struct Table {
    pub games: Vec<Game>,
    pub rows: Vec<usize>,
    pub ticked: BTreeSet<usize>,
    pub removing: BTreeSet<PathBuf>,
    pub page: Page,
    search: String,
    views: [View; 6],
}

/* =============================================================================================
 * Pages and filters
 * ---------------------------------------------------------------------------------------------
 * Reading the list again keeps the ticks and the current game where they were, and changing
 * page keeps the same game in front if it is there too.
 * =========================================================================================== */

impl Table {
    pub fn new(games: Vec<Game>) -> Self {
        let mut table = Self {
            games,
            ..Self::default()
        };
        for view in &mut table.views[1..] {
            view.sort = Some((Column::Name, true));
        }
        table.open(Page::Queue);
        table
    }

    fn view(&mut self) -> &mut View {
        &mut self.views[self.page as usize]
    }

    pub fn open(&mut self, page: Page) {
        let current = self.current();
        self.page = page;
        self.removing.clear();
        if current.is_some_and(|g| self.games[g].on_page(page)) {
            self.view().current = current;
        }
        self.refresh();
    }

    pub fn set_games(&mut self, games: Vec<Game>) {
        let new: HashMap<_, _> = games
            .iter()
            .zip(0..)
            .map(|(g, i)| (g.key.clone(), i))
            .collect();
        let old = std::mem::replace(&mut self.games, games);
        let moved = |i: usize| new.get(&old[i].key).copied();
        self.ticked = self.ticked.iter().filter_map(|&i| moved(i)).collect();
        for view in &mut self.views {
            view.current = view.current.and_then(moved);
            view.anchor = view.anchor.and_then(moved);
        }
        let games = &self.games;
        self.removing
            .retain(|dir| games.iter().any(|g| g.dir == *dir));
        self.refresh();
    }

    pub fn search(&mut self, text: &str) {
        self.search = text.trim().to_lowercase();
        self.refresh();
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.view().filter = filter;
        self.refresh();
    }

    pub fn filter(&self) -> Filter {
        self.views[self.page as usize].filter
    }

    pub fn sort_by(&mut self, column: Column) {
        let ascending = self.sort() != Some((column, true));
        self.view().sort = Some((column, ascending));
        self.refresh();
    }

    pub fn sort(&self) -> Option<(Column, bool)> {
        self.views[self.page as usize].sort
    }

    pub fn current(&self) -> Option<usize> {
        self.views[self.page as usize].current
    }

    pub fn current_row(&self) -> Option<usize> {
        self.row_of(self.current())
    }

    pub fn count(&self, page: Page, filter: Filter) -> usize {
        let shown = |g: &&Game| g.on_page(page) && g.matches(filter);
        self.games.iter().filter(shown).count()
    }

    pub fn ticked_here(&self) -> usize {
        self.rows.iter().filter(|g| self.ticked.contains(g)).count()
    }

    pub fn to_copy(&self) -> impl Iterator<Item = &Game> {
        let games = self.ticked.iter().map(|&g| &self.games[g]);
        games.filter(|g| g.in_library && !g.on_usb)
    }

    pub fn refresh(&mut self) {
        let (page, filter) = (self.page, self.filter());
        self.rows = (0..self.games.len())
            .filter(|&g| {
                let game = &self.games[g];
                game.on_page(page) && game.matches(filter) && game.contains(&self.search)
            })
            .collect();
        if let Some((column, ascending)) = self.sort() {
            self.rows.sort_by(|&a, &b| {
                let order = compare(&self.games[a], &self.games[b], column);
                if ascending { order } else { order.reverse() }
            });
        }
        let row = self.current_row().unwrap_or(0);
        let current = self.rows.get(row).copied();
        self.view().current = current;
    }

    fn row_of(&self, game: Option<usize>) -> Option<usize> {
        self.rows.iter().position(|&g| Some(g) == game)
    }

    /* =========================================================================================
     * Selection
     * -----------------------------------------------------------------------------------------
     * A click makes a row current; Ctrl also ticks it and Shift ticks everything since the last
     * plain click. Batch actions reach only the games the user can see. Removing names every
     * game that goes away, since a download can hold several.
     * ======================================================================================= */

    pub fn click(&mut self, row: usize, ctrl: bool, shift: bool) {
        let Some(&game) = self.rows.get(row) else {
            return;
        };
        let previous = self.current();
        let view = self.view();
        view.current = Some(game);
        if shift {
            let anchor = *view.anchor.get_or_insert(previous.unwrap_or(game));
            let anchor = self.row_of(Some(anchor)).unwrap_or(row);
            self.ticked
                .extend(&self.rows[anchor.min(row)..=anchor.max(row)]);
            return;
        }
        view.anchor = Some(game);
        if ctrl {
            self.tick(row);
        }
    }

    pub fn tick(&mut self, row: usize) {
        if let Some(&game) = self.rows.get(row)
            && !self.ticked.remove(&game)
        {
            self.ticked.insert(game);
        }
    }

    pub fn tick_all(&mut self) {
        if self.ticked_here() == self.rows.len() {
            self.ticked.retain(|g| !self.rows.contains(g));
        } else {
            self.ticked.extend(&self.rows);
        }
    }

    pub fn ask_remove(&mut self, menu: bool) {
        let ticked = |g: &&usize| self.ticked.contains(g);
        let one = self.current().filter(|g| menu && !self.ticked.contains(g));
        let games: Vec<_> = match one {
            Some(game) => vec![game],
            None => self.rows.iter().filter(ticked).copied().collect(),
        };
        self.removing = games.iter().map(|&g| self.games[g].dir.clone()).collect();
    }

    pub fn to_remove(&self) -> impl Iterator<Item = &Game> {
        self.games.iter().filter(|g| self.removing.contains(&g.dir))
    }

    pub fn step(&mut self, delta: isize, shift: bool) {
        let last = self.rows.len().saturating_sub(1);
        let row = self
            .current_row()
            .map_or(0, |row| row.saturating_add_signed(delta).min(last));
        self.click(row, false, shift);
    }
}

impl Game {
    fn on_page(&self, page: Page) -> bool {
        match page {
            Page::Queue => self.in_queue,
            Page::Library | Page::Covers | Page::Usb => self.in_library,
            Page::Settings | Page::Guide => false,
        }
    }

    fn matches(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::Active => matches!(self.state, State::Working | State::Waiting | State::Paused),
            Filter::Ready => self.state == State::Ready,
            Filter::Problems => self.state == State::Failed,
            Filter::NotOnUsb => !self.on_usb,
            Filter::NoCover => self.case == slint::Image::default(),
        }
    }

    fn contains(&self, search: &str) -> bool {
        self.name.to_lowercase().contains(search) || self.title_id.to_lowercase().contains(search)
    }
}

fn compare(a: &Game, b: &Game, column: Column) -> Ordering {
    match column {
        Column::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Column::Size => a.size.total_cmp(&b.size),
        Column::Status => (a.state as i32, a.on_usb)
            .cmp(&(b.state as i32, b.on_usb))
            .then(a.progress.total_cmp(&b.progress)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, size: f32, state: State) -> Game {
        Game {
            name: name.into(),
            dir: name.into(),
            title_id: format!("FFED{size}"),
            size,
            state,
            in_queue: true,
            in_library: state == State::Ready,
            ..Game::default()
        }
    }

    fn table() -> Table {
        Table::new(vec![
            game("delta", 4.0, State::Ready),
            game("Alpha", 1.0, State::Working),
            game("charlie", 3.0, State::Failed),
            game("Bravo", 2.0, State::Ready),
        ])
    }

    fn ticked(t: &Table) -> Vec<usize> {
        t.ticked.iter().copied().collect()
    }

    #[test]
    fn sorting_reverses_and_keeps_the_current_game() {
        let mut t = table();
        t.click(1, false, false);
        t.sort_by(Column::Name);
        assert_eq!(t.rows, [1, 3, 2, 0]);
        t.sort_by(Column::Name);
        assert_eq!(t.rows, [0, 2, 3, 1]);
        t.sort_by(Column::Size);
        assert_eq!(t.rows, [1, 3, 2, 0]);
        assert_eq!((t.current(), t.current_row()), (Some(1), Some(0)));
    }

    #[test]
    fn a_plain_click_never_changes_the_ticks() {
        let mut t = table();
        t.click(2, true, false);
        t.click(0, false, false);
        assert_eq!((ticked(&t), t.current()), (vec![2], Some(0)));
        t.click(2, true, false);
        assert!(t.ticked.is_empty());
    }

    #[test]
    fn shift_ticks_the_range_from_the_last_plain_click() {
        let mut t = table();
        t.click(1, false, false);
        t.click(3, false, true);
        assert_eq!(ticked(&t), [1, 2, 3]);
        t.click(0, false, true);
        assert_eq!(ticked(&t), [0, 1, 2, 3]);
    }

    #[test]
    fn arrows_stop_at_the_ends_and_tick_with_shift() {
        let mut t = table();
        t.step(-1, false);
        assert_eq!(t.current_row(), Some(0));
        t.step(1, true);
        t.step(1, true);
        assert_eq!(ticked(&t), [0, 1, 2]);
        t.step(100, false);
        assert_eq!(t.current_row(), Some(3));
    }

    #[test]
    fn batch_actions_do_not_reach_hidden_games() {
        let mut t = table();
        t.tick_all();
        t.search(" AL ");
        assert_eq!((t.rows.clone(), t.ticked_here()), (vec![1], 1));
        t.tick_all();
        assert_eq!(ticked(&t), [0, 2, 3]);
        t.search("ffed3");
        assert_eq!(t.rows, [2]);
        t.search("");
        t.set_filter(Filter::Problems);
        assert_eq!((t.rows.clone(), t.current()), (vec![2], Some(2)));
    }

    #[test]
    fn pages_share_the_ticks_and_only_finished_games_are_copied() {
        let mut t = table();
        t.games[3].on_usb = true;
        t.tick_all();
        t.open(Page::Library);
        assert_eq!((t.rows.clone(), t.ticked_here()), (vec![3, 0], 2));
        assert_eq!(t.to_copy().map(|g| g.size).sum::<f32>(), 4.0);
        assert_eq!(t.count(Page::Library, Filter::NotOnUsb), 1);
    }

    #[test]
    fn reading_the_list_again_keeps_the_selection() {
        let mut t = table();
        for g in &mut t.games {
            g.key = g.name.clone();
        }
        t.click(2, true, false);
        let mut games = t.games.clone();
        games.remove(0);
        games.push(game("new", 9.0, State::Waiting));
        t.set_games(games);
        assert_eq!((ticked(&t), t.current()), (vec![1], Some(1)));
        assert_eq!(t.games[1].name, "charlie");
        t.set_games(vec![]);
        assert_eq!((t.ticked.len(), t.current()), (0, None));
    }

    #[test]
    fn removing_reaches_the_row_of_the_menu_and_names_every_game() {
        let names = |t: &Table| t.to_remove().map(|g| g.name.clone()).collect::<Vec<_>>();
        let mut t = table();
        t.click(0, true, false);
        t.click(3, true, false);
        t.click(2, false, false);
        t.ask_remove(true);
        assert_eq!(names(&t), ["charlie"]);
        t.ask_remove(false);
        assert_eq!(names(&t), ["delta", "Bravo"]);
        t.click(0, false, false);
        t.ask_remove(true);
        assert_eq!(names(&t), ["delta", "Bravo"]);

        let mut games = t.games.clone();
        games[1].dir = "delta".into();
        games.remove(3);
        t.set_games(games);
        assert_eq!(names(&t), ["delta", "Alpha"]);
        t.open(Page::Library);
        assert!(names(&t).is_empty());
    }

    #[test]
    fn an_empty_list_ignores_every_input() {
        let mut t = Table::new(vec![]);
        t.step(1, true);
        t.click(0, true, false);
        t.tick(0);
        t.tick_all();
        t.ask_remove(true);
        assert!(t.removing.is_empty());
        assert_eq!((t.current(), t.ticked.len()), (None, 0));
    }
}
