use windows::Win32::Foundation::COLORREF;

pub(super) const TEXT_COLOR: COLORREF = COLORREF(0);

pub(super) const WINDOW_MARGIN: i32 = 13;
pub(super) const LABEL_HEIGHT: i32 = 24;
pub(super) const WINDOW_LABEL_TOP: i32 = 10;
pub(super) const PICKER_TOP: i32 = 37;
pub(super) const PICKER_RESERVED_HEIGHT: i32 = 228;
pub(super) const PICKER_COLUMN_INSET: i32 = 4;

pub(super) const SINK_LABEL_BOTTOM_OFFSET: i32 = 188;
pub(super) const SINK_BOTTOM_OFFSET: i32 = 161;
pub(super) const COMBO_DROPDOWN_HEIGHT: i32 = 300;

pub(super) const BUTTONS_BOTTOM_OFFSET: i32 = 131;
pub(super) const BUTTONS_ROW_HEIGHT: i32 = 34;

pub(super) const START_BUTTON_TOP: i32 = 3;
pub(super) const START_BUTTON_RIGHT_INSET: i32 = 3;
pub(super) const START_BUTTON_WIDTH: i32 = 90;
pub(super) const START_BUTTON_HEIGHT: i32 = 23;

pub(super) const CONTROL_GAP: i32 = 6;
pub(super) const RESOLUTION_COMBO_TOP: i32 = 3;
pub(super) const RESOLUTION_COMBO_WIDTH: i32 = 150;
pub(super) const RESOLUTION_LABEL_PADDING: i32 = 7;
pub(super) const RESOLUTION_LABEL_TOP: i32 = 8;
pub(super) const RESOLUTION_LABEL_HEIGHT: i32 = 15;

pub(super) const STATUS_BOTTOM_OFFSET: i32 = 94;
pub(super) const STATUS_HEIGHT: i32 = 64;

pub(super) const UPDATE_LINK_RIGHT_INSET: i32 = 16;
pub(super) const UPDATE_LINK_BOTTOM_OFFSET: i32 = 30;
pub(super) const UPDATE_LINK_HEIGHT: i32 = 20;
pub(super) const LINK_MEASURE_FALLBACK_PADDING: i32 = 10;

pub(super) const BUTTON_TEXT_LEFT_PADDING: i32 = 3;
pub(super) const BUTTON_TEXT_RIGHT_PADDING: i32 = 4;
pub(super) const BUTTON_FOCUS_INSET: i32 = 3;

pub(super) const LABEL_TEXT_LEFT_PADDING: i32 = 3;
pub(super) const LABEL_TEXT_RIGHT_PADDING: i32 = 4;
pub(super) const COMBO_ITEM_TEXT_PADDING: i32 = 2;

pub(super) const ROW_CHECKBOX_LEFT: i32 = 8;
pub(super) const ROW_CHECKBOX_SIZE: i32 = 14;
pub(super) const ROW_THUMBNAIL_LEFT: i32 = 32;
pub(super) const ROW_THUMBNAIL_WIDTH: i32 = crate::preview::WIDTH;
pub(super) const ROW_THUMBNAIL_HEIGHT: i32 = crate::preview::HEIGHT;
pub(super) const ROW_TEXT_GAP: i32 = 11;
pub(super) const ROW_TEXT_RIGHT_PADDING: i32 = 8;
