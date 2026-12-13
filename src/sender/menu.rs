use crate::back::menu_input::MenuInput;

/// State for the menu, held by the main loop while the menu is open.
pub struct MenuState {
    pub names: Vec<String>,
    pub cursor: usize,
}

impl MenuState {
    pub fn new(names: Vec<String>) -> Self {
        Self { names, cursor: 0 }
    }

    /// Returns true if the cursor moved.
    pub fn handle(&mut self, ev: MenuInput) -> MenuAction {
        match ev {
            MenuInput::Up => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    MenuAction::Redraw
                } else {
                    MenuAction::None
                }
            }
            MenuInput::Down => {
                if self.cursor + 1 < self.names.len() {
                    self.cursor += 1;
                    MenuAction::Redraw
                } else {
                    MenuAction::None
                }
            }
            MenuInput::Confirm => MenuAction::Confirm(self.cursor),
            MenuInput::Cancel => MenuAction::Cancel,
            MenuInput::Quit => MenuAction::Quit,
            MenuInput::Left | MenuInput::Right => MenuAction::None,
        }
    }
}

/// What the main loop should do after handling a menu event.
pub enum MenuAction {
    None,
    Redraw,
    Confirm(usize),
    Cancel,
    Quit,
}