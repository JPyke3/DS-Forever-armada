use super::*;
use crate::input_controls::spellbook::SaveTarget;
use iced::widget::column;

impl State {
    pub(super) fn local_dialog<'a>(
        &self,
        session: &local::Session,
        fields: &Value,
        art: &Art,
        display: Display,
    ) -> Pane<'a> {
        let item = local::item_for(fields, session.spell).unwrap_or(&Value::Null);
        let name = word(&item["n"]);
        let icon = icon_id(&item["i"]);
        let title = column![
            heading(if name.is_empty() {
                tr("Bind spell").into()
            } else {
                format!("{} {}", tr("Bind"), name)
            })
            .size(23),
            text(word(&item["sub"])).size(14),
        ]
        .width(Fill);
        let picking = matches!(session.phase, Phase::Pick);
        let snapshot = Snapshot::read(fields);
        let stamp = self.stamp(snapshot.as_ref());
        let edit = |action| Msg::Book(Event::Edit(stamp, action));
        let header = row![
            picture(art, icon, &name, 45),
            title,
            action(command(display, Face::B, "Cancel"), false)
                .padding([8, 16])
                .on_press_maybe(picking.then(|| edit(Edit::Back))),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let mut page = column![header].spacing(7).height(Fill);
        let info = self.local_status(fields);
        if matches!(session.phase, Phase::Saving) {
            return review_panel(
                page.into(),
                column![heading(tr(info).to_owned()).size(23)].align_x(Alignment::Center),
            );
        }
        if item.is_null() {
            return page
                .push(note(tr("This spell is no longer in the Spellbook.")))
                .into();
        }
        let Some(snapshot) = snapshot else {
            return page.push(note(tr(info).to_owned())).into();
        };

        let tab = |caption: &'static str, dest| {
            action(text(tr(caption)).size(14).center(), dest == session.dest)
                .width(Fill)
                .on_press_maybe((picking && dest != session.dest).then(|| edit(Edit::Tab(dest))))
        };
        let [left, right] = display.glyphs.bumpers();
        let mut tabs = row![
            left.view(22.),
            tab("Out of combat", Destination::Controller { combat: false }),
            tab("In combat", Destination::Controller { combat: true }),
        ]
        .align_y(Alignment::Center)
        .spacing(5);
        if snapshot.bar(false).is_some() {
            tabs = tabs.push(tab("Tap to cast", Destination::Bar { combat: false }));
        }
        if snapshot.bar(true).is_some() {
            tabs = tabs.push(tab(
                "Tap to cast in combat",
                Destination::Bar { combat: true },
            ));
        }

        tabs = tabs.push(right.view(22.));
        let form_name = |form: u8| {
            if form == 0 {
                tr("Caster").to_owned()
            } else {
                snapshot
                    .forms
                    .get(usize::from(form - 1))
                    .map_or_else(String::new, |form| word(&form["n"]))
            }
        };
        if matches!(session.dest, Destination::Controller { .. }) && !snapshot.forms.is_empty() {
            let next = (session.form + 1) % (snapshot.forms.len() as u8 + 1);
            tabs = tabs.push(
                action(
                    text(format!("{} ›", form_name(session.form)))
                        .size(14)
                        .center(),
                    false,
                )
                .on_press_maybe(picking.then(|| edit(Edit::Form(next)))),
            );
        }
        page = page.push(tabs);
        let review = session.phase.target();
        let combat = match session.dest {
            Destination::Controller { combat } | Destination::Bar { combat } => combat,
        };
        let context = if combat {
            tr("In combat")
        } else {
            tr("Out of combat")
        };

        let (page, details) = match session.dest {
            Destination::Controller { .. } => {
                let Some(wing) = snapshot.wings(combat, session.form) else {
                    return page.push(note(tr("Binding slots changed."))).into();
                };
                let side = |label: &'static str, side| {
                    action(text(tr(label)).size(14).center(), side == session.side).on_press_maybe(
                        (picking && side != session.side).then(|| edit(Edit::Side(side))),
                    )
                };
                page = page.push(
                    row![
                        side("Press", Side::Press),
                        side("Alternate", Side::Alternate)
                    ]
                    .spacing(5),
                );
                let pinned = match review {
                    Some(SaveTarget::Controller { set, .. }) => Some(set),
                    _ => None,
                };
                let diagram = wings::Diagram::new(
                    &self.preview,
                    wings::Input::Local {
                        stamp,
                        combat,
                        form: session.form,
                        side: session.side,
                    },
                    wing,
                    pinned,
                    display,
                    art,
                );
                let page = wing_page(
                    page,
                    diagram,
                    tr(if info.is_empty() {
                        "Tap a slot or press its controller button. Hold a slot for its alternate."
                    } else {
                        info
                    }),
                    display,
                );
                let details = match review {
                    Some(SaveTarget::Controller { set, pos, side, .. }) => {
                        let slot = &wing["sets"][usize::from(set - 1)][usize::from(pos - 1)];
                        let alternate = if slot["alt"]["dt"] == 1 {
                            tr("Double tap")
                        } else {
                            tr("Hold")
                        };
                        let (old, kept, side, other) = match side {
                            Side::Press => (&slot["press"], &slot["alt"], tr("Press"), alternate),
                            Side::Alternate => {
                                (&slot["alt"], &slot["press"], alternate, tr("Press"))
                            }
                        };
                        let location =
                            joined([context.to_owned(), form_name(session.form), side.into()]);
                        Some(Details {
                            target: row![chord(set, pos, display, 25.), text(location).size(16)]
                                .spacing(9)
                                .align_y(Alignment::Center)
                                .into(),
                            old,
                            name: assignment_name(old),
                            keeps: kept.is_object().then(|| {
                                tr_format(
                                    "{side} still casts {name}.",
                                    &[("side", &other), ("name", &assignment_name(kept))],
                                )
                            }),
                            remove: false,
                        })
                    }
                    _ => None,
                };
                (page, details)
            }
            Destination::Bar { .. } => {
                let Some(bar) = snapshot.bar(combat) else {
                    return page.push(note(tr("Tap-to-cast slots changed."))).into();
                };
                for group in BarSlot::ALL.chunks(4) {
                    let mut band = row![].spacing(5);
                    for &slot in group {
                        let entry = local::bar_entry(bar, combat, slot);
                        let name = entry
                            .map(|entry| cast_slot_name(entry, &fields["spellbook"]))
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| tr("Empty").into());
                        let button = crate::rooms::cursor_action(
                            text(format!("{} · {name}", slot.number())).center(),
                            session.bar_slot == slot,
                        )
                        .width(Fill)
                        .height(65);
                        let target = SaveTarget::Bar { combat, slot };
                        let button = if picking && entry.is_none_or(|entry| entry["q"] != 1) {
                            focus::confirm_button(button, edit(Edit::Pick(target)))
                        } else {
                            button.into()
                        };
                        band = band.push(button);
                    }
                    page = page.push(band);
                }
                let page = page.push(note(tr(info).to_owned())).into();
                let details = match review {
                    Some(SaveTarget::Bar { slot, .. }) => {
                        let old = local::bar_entry(bar, combat, slot).unwrap_or(&Value::Null);
                        Some(Details {
                            target: text(format!(
                                "{} {} · {context}",
                                tr("Tap-to-cast slot"),
                                slot.number()
                            ))
                            .size(16)
                            .into(),
                            old,
                            name: cast_slot_name(old, &fields["spellbook"]),
                            keeps: None,
                            remove: local::removes_spell(old, item, session.spell),
                        })
                    }
                    _ => None,
                };
                (page, details)
            }
        };
        let Some(details) = details else { return page };
        let empty = !details.old.is_object();
        let title = if details.remove {
            tr_format("Remove {name}?", &[("name", &name)])
        } else if empty {
            tr_format("Bind {name}?", &[("name", &name)])
        } else {
            tr_format("Replace {name}?", &[("name", &details.name)])
        };
        let old_name = if empty { tr("Empty") } else { &details.name };
        let next = if details.remove {
            skill(art, None, tr("Empty"), &Value::Null)
        } else {
            skill(art, icon, &name, &item["sub"])
        };
        let mut modal = column![
            heading(title).center().size(26),
            details.target,
            row![
                skill(art, icon_id(&details.old["i"]), old_name, &Value::Null),
                text("→")
                    .shaping(text::Shaping::Advanced)
                    .size(30)
                    .color(GOLD),
                next,
            ]
            .align_y(Alignment::Center),
        ]
        .align_x(Alignment::Center)
        .spacing(13);
        if let Some(kept) = details.keeps {
            modal = modal.push(text(kept).color(color("#bce9ff")));
        }
        let back = action(
            container(command(display, Face::B, "Back")).center_x(Fill),
            true,
        )
        .width(Fill)
        .padding(9);
        let save = action(
            container(command(display, Face::A, "Save")).center_x(Fill),
            false,
        )
        .width(Fill)
        .padding(9)
        .style(|t, s| skin::button_style(t, skin::Button::Red, s));
        modal = modal.push(
            row![
                focus::confirm_button(back, edit(Edit::Back)),
                focus::confirm_button(save, edit(Edit::Save)),
            ]
            .spacing(16),
        );
        review_panel(page, modal)
    }
}

struct Details<'a, 'b> {
    target: Pane<'a>,
    old: &'b Value,
    name: String,
    keeps: Option<String>,
    remove: bool,
}
