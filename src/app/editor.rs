// SPDX-License-Identifier: GPL-3.0-only

//! The editor: the tiles, and the way to the rest of the settings.

use super::*;

impl App {
    /// The editor: the tiles, arranged where they show; everything else is
    /// in the settings window, a row away at the bottom.
    pub(super) fn edit_page(&self) -> Element<'_, Message> {
        let header = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(button::icon(icon::from_name("go-previous-symbolic")).padding(8).on_press(Message::Page(Page::Main)))
            .push(text::title4(T.edit).width(Length::Fill))
            .push(widget::tooltip(
                button::icon(icon::from_name("edit-undo-symbolic")).padding(8).on_press(Message::ResetTiles),
                text::caption(T.reset),
                widget::tooltip::Position::Bottom,
            ));
        // As COSMIC's own applets end: a row to their settings.
        let settings = button::custom(text::body(T.orbit_settings))
            .class(theme::Button::MenuItem)
            .padding([8, 10])
            .width(Length::Fill)
            .on_press(Message::OpenSettings(None));
        widget::Column::new()
            .spacing(12)
            .push(header)
            .push(self.edit_tiles())
            .push(
                widget::Column::new()
                    .spacing(4)
                    .push(widget::divider::horizontal::light())
                    .push(settings),
            )
            .into()
    }

    /// The editor's tiles: the shown ones as they lay out (drag to move,
    /// click to resize, − to hide), and the others to add.
    pub(super) fn edit_tiles(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(10);

        // The shown tiles, as they lay out: drag to move, click to resize.
        let mut grid = widget::Column::new().spacing(8);
        for row in rows(&self.prefs.tiles, &self.prefs.small) {
            let mut line = widget::Row::new().spacing(8);
            let mut used = 0;
            for (i, tile) in row {
                let small = self.prefs.small.contains(&tile);
                let width = if small { 1 } else { 2 };
                used += width;
                let mut inner = widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(icon::icon(self.tile(tile).icon).size(18));
                if !small {
                    inner = inner.push(
                        widget::container(text::body(self.tile_name(tile)).wrapping(iced::widget::text::Wrapping::None))
                            .width(Length::Fill)
                            .clip(true),
                    );
                } else {
                    inner = inner.push(widget::space().width(Length::Fill));
                }
                inner = inner.push(
                    button::icon(icon::from_name("list-remove-symbolic"))
                        .class(style::picked())
                        .padding(2)
                        .on_press(Message::ShowTile(tile, false)),
                );
                let dragged = self.drag == Some(i);
                let target = self.drag.is_some() && self.drag_over == Some(i) && !dragged;
                let cell = container(inner)
                    .padding([10, 10])
                    .height(Length::Fixed(52.0))
                    .width(Length::Fill)
                    .class(theme::Container::custom(move |theme| {
                        let cosmic = theme.cosmic();
                        container::Style {
                            background: Some(Color::from(cosmic.button.base).scale_alpha(if dragged { 0.5 } else { 1.0 }).into()),
                            text_color: Some(cosmic.button.on.into()),
                            icon_color: Some(cosmic.button.on.into()),
                            border: iced::Border {
                                color: if target { cosmic.accent_color().into() } else { Color::TRANSPARENT },
                                width: 2.0,
                                radius: cosmic.corner_radii.radius_m.into(),
                            },
                            ..Default::default()
                        }
                    }));
                line = line.push(
                    container(
                        widget::mouse_area(cell)
                            .interaction(iced::mouse::Interaction::Grab)
                            .on_press(Message::DragStart(i))
                            .on_enter(Message::DragOver(i))
                            .on_release(Message::DragEnd),
                    )
                    .width(Length::FillPortion(width)),
                );
            }
            if used < 4 {
                line = line.push(widget::space().width(Length::FillPortion(4 - used)));
            }
            grid = grid.push(line);
        }
        column = column.push(
            container(grid).padding(8).width(Length::Fill).class(theme::Container::custom(|theme| {
                let cosmic = theme.cosmic();
                container::Style {
                    border: iced::Border {
                        color: cosmic.accent_color().into(),
                        width: 1.0,
                        radius: cosmic.corner_radii.radius_m.into(),
                    },
                    ..Default::default()
                }
            })),
        );

        // The others, to add.
        let hidden: Vec<Tile> = Tile::ALL
            .into_iter()
            .chain(self.prefs.custom.iter().map(|c| Tile::Custom(c.id)))
            .filter(|t| !self.prefs.tiles.contains(t) && self.available(*t))
            .collect();
        if !hidden.is_empty() {
            column = column.push(text::heading(T.add));
            for four in hidden.chunks(4) {
                let mut line = widget::Row::new().spacing(8);
                for tile in four {
                    let cell = widget::Column::new()
                        .spacing(4)
                        .align_x(Alignment::Center)
                        .push(
                            button::custom(
                                widget::Row::new()
                                    .spacing(4)
                                    .align_y(Alignment::Center)
                                    .push(icon::icon(self.tile(*tile).icon).size(18))
                                    .push(icon::from_name("list-add-symbolic").size(12)),
                            )
                            .class(style::tile(false))
                            .padding([12, 14])
                            .on_press(Message::ShowTile(*tile, true)),
                        )
                        .push(text::caption(self.tile_name(*tile)).align_x(iced::alignment::Horizontal::Center));
                    line = line.push(widget::container(cell).center_x(Length::FillPortion(1)));
                }
                for _ in four.len()..4 {
                    line = line.push(widget::space().width(Length::FillPortion(1)));
                }
                column = column.push(line);
            }
        }

        widget::Column::new()
            .spacing(16)
            .push(widget::Column::new().spacing(10).push(text::caption(T.edit_hint)).push(column))
            .push(group(T.your_tiles, T.your_tiles_hint, self.edit_custom()))
            .into()
    }

    /// The user's own tiles: each to change, a new one, launchers to add.
    pub(super) fn edit_custom(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(8);
        if let Some(form) = &self.custom_form {
            let field = |label: &'static str, hint: &'static str, value: &str, which: CustomField| {
                widget::Column::new()
                    .spacing(4)
                    .push(text::body(label))
                    .push(widget::text_input(hint, value.to_string()).on_input(move |v| Message::CustomForm(which, v)))
            };
            let ready = !form.name.trim().is_empty() && !form.command.trim().is_empty();
            let mut buttons = widget::Row::new().spacing(8).push(widget::space().width(Length::Fill));
            if form.id != 0 {
                buttons = buttons.push(button::destructive(T.delete).on_press(Message::DeleteCustom));
            }
            buttons = buttons
                .push(button::standard(T.cancel).on_press(Message::CancelCustom))
                .push(button::suggested(T.save).on_press_maybe(ready.then_some(Message::SaveCustom)));
            return column
                .push(field(T.name, "", &form.name, |c| &mut c.name))
                .push(field(T.command, "cosmic-term", &form.command, |c| &mut c.command))
                .push(field(T.icon_name, "application-x-executable-symbolic", &form.icon, |c| &mut c.icon))
                .push(described(
                    field(T.status_command, "systemctl --user is-active -q syncthing", &form.status, |c| &mut c.status).into(),
                    T.status_command_hint,
                ))
                .push(switch(T.ask_first, form.confirm, Message::CustomConfirm))
                .push(buttons)
                .into();
        }
        for c in &self.prefs.custom {
            let icon = if c.icon.trim().is_empty() { "application-x-executable-symbolic" } else { c.icon.trim() };
            column = column.push(
                button::custom(
                    widget::Row::new()
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .push(icon::from_name(icon).size(18))
                        .push(
                            widget::Column::new()
                                .push(text::body(c.name.as_str()))
                                .push(text::caption(c.command.as_str()).wrapping(iced::widget::text::Wrapping::None))
                                .width(Length::Fill),
                        )
                        .push(icon::from_name("edit-symbolic").size(16)),
                )
                .class(style::flat())
                .padding([6, 8])
                .width(Length::Fill)
                .on_press(Message::EditCustom(Some(c.id))),
            );
        }
        column = column.push(button::standard(T.new_tile).leading_icon(icon::from_name("list-add-symbolic")).on_press(Message::EditCustom(None)));
        // Installed launchers not yet a tile.
        let offered: Vec<Suggestion> = self
            .suggestions
            .iter()
            .copied()
            .filter(|s| !self.prefs.custom.iter().any(|c| c.command == s.command))
            .collect();
        if !offered.is_empty() {
            column = column.push(text::body(T.suggestions));
            let row = offered.into_iter().fold(widget::Row::new().spacing(6), |row, s| {
                row.push(
                    button::custom(
                        widget::Row::new()
                            .spacing(6)
                            .align_y(Alignment::Center)
                            .push(icon::from_name(s.icon).size(16))
                            .push(text::caption(s.name)),
                    )
                    .class(style::tile(false))
                    .padding([6, 10])
                    .on_press(Message::AddSuggestion(s)),
                )
            });
            column = column.push(widget::scrollable::horizontal(row.padding([0, 0, 8, 0])));
        }
        column.into()
    }
}
