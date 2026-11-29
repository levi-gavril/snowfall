//! The dog's menu: a "Dog" sub-menu in the tray (and in the menu bar on
//! macOS), and the same menu on a right-click on the dog itself.
//!
//! The items carry fixed ids (100–149) that [`command`] turns back into
//! engine commands, so every platform shares one model.

use crate::bodies::Toy;
use crate::config::{DogCoat, DogConfig};
use crate::dog::Trick;
use crate::engine::Command;
use crate::interaction::{ContextMenu, MenuItem, MenuKind};

/// "Dog on the desktop" (checked while it is).
pub const ON: u32 = 100;
pub const CALL: u32 = 101;
pub const WHISTLE: u32 = 102;
/// First of the toys, in [`Toy::ALL`] order.
pub const TOY: u32 = 110;
/// First of the tricks, in [`Trick::ALL`] order.
pub const TRICK: u32 = 120;
pub const TREAT: u32 = 130;
pub const NAP: u32 = 131;
/// "Plays with my pointer" (checked while it may).
pub const POINTER: u32 = 132;
/// First of the coats, in [`DogCoat::ALL`] order.
pub const COAT: u32 = 140;
/// Every id of the dog menu is in `FIRST..=LAST`.
pub const FIRST: u32 = 100;
pub const LAST: u32 = 149;

/// The dog menu's items for the dog's settings. Things to ask of the dog
/// are greyed out while it is not on the desktop.
pub fn items(dog: &DogConfig) -> Vec<MenuItem> {
    let on = dog.enabled;
    let ask = |label: &str, id: u32| MenuItem { enabled: on, ..MenuItem::action(label, id, false) };
    let toys = Toy::ALL.iter().enumerate().map(|(i, t)| ask(t.name(), TOY + i as u32)).collect();
    let tricks = Trick::ALL.iter().enumerate().map(|(i, t)| ask(t.name(), TRICK + i as u32)).collect();
    let coats = DogCoat::ALL.iter().enumerate().map(|(i, c)| MenuItem::action(c.name(), COAT + i as u32, dog.coat == *c)).collect();
    vec![
        MenuItem::action("Dog on the desktop", ON, on),
        ask("Call the dog", CALL),
        ask("Whistle (at the pointer)", WHISTLE),
        MenuItem::separator(),
        MenuItem::sub("Toys", toys),
        MenuItem::sub("Tricks", tricks),
        ask("Treat", TREAT),
        MenuItem::sub("Coat", coats),
        ask("Nap time", NAP),
        MenuItem::separator(),
        MenuItem::action("Plays with my pointer", POINTER, dog.steal_cursor),
    ]
}

/// The command for a dog menu id (`None` for anything else).
pub fn command(id: u32) -> Option<Command> {
    let at = |base: u32, n: usize| id.checked_sub(base).map(|i| i as usize).filter(|i| *i < n);
    match id {
        ON => Some(Command::ToggleDog),
        CALL => Some(Command::CallDog),
        WHISTLE => Some(Command::Whistle),
        TREAT => Some(Command::DogTreat),
        NAP => Some(Command::DogNap),
        POINTER => Some(Command::ToggleDogPointer),
        _ => {
            if let Some(i) = at(TOY, Toy::ALL.len()) {
                Some(Command::DropToy(Toy::ALL[i]))
            } else if let Some(i) = at(TRICK, Trick::ALL.len()) {
                Some(Command::DogTrick(Trick::ALL[i]))
            } else {
                at(COAT, DogCoat::ALL.len()).map(|i| Command::SetDogCoat(DogCoat::ALL[i]))
            }
        }
    }
}

/// The menu a right-click on the dog opens.
pub fn context_menu(dog: &DogConfig) -> ContextMenu {
    let mut all = vec![MenuItem::header("Dog"), MenuItem::separator()];
    all.extend(items(dog));
    ContextMenu::of(MenuKind::Dog, all)
}
