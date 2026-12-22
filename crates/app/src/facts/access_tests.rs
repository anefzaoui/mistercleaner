//! System Info for people who use a screen reader or only the keys (#130), checked from the
//! outside: the view is run frame by frame without a window, given keys and a reader's requests,
//! and read back through the tree a reader is given and through what it copies. Every page is made
//! up (access_pages.rs).

use std::collections::{HashMap, HashSet};

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, SortDirection, Toggled, TreeId};
use egui::{Event, Key, Modifiers, Rect, pos2, vec2};
use mcl_sysinfo::copy::{self, Piece};
use mcl_sysinfo::{Chip, Column, Item, Page, Row, Section, Table};

use super::access_pages;
use super::sort_tests::Harness;

const NONE: Modifiers = Modifiers::NONE;

fn page(sections: Vec<Section>) -> Page {
    Page {
        id: "test".into(),
        title: "Test page".into(),
        sections,
    }
}
