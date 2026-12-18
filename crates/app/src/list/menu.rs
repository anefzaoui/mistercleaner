//! A list's context menu: opened by a right-click over the rows, Shift+F10 or the Menu key; its
//! items act on the list's selection. Up and Down move through it, Enter or Space picks, Escape
//! or a press anywhere else closes it.

use egui::{Id, Key, Order, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::text::{self, UI};
use crate::theme;

