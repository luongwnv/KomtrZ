use super::Ctx;
use crate::data::{Iface, IfaceKind};
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure, alpha};
use crate::widgets::{self as w, Tone, icon_glyph};
use egui::{Align, CursorIcon, Frame, Layout, Margin, Sense, Ui, vec2};

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let net = &f.s.net;
    let tint = t.tint(Measure::Network);
    let (dn, du) = fmt::net_rate_parts(net.rx_rate);
    let (un, uu) = fmt::net_rate_parts(net.tx_rate);
    c.sticky = Some(super::Sticky {
        values: vec![("Download".into(), dn, format!(" {du}")), ("Upload".into(), un, format!(" {uu}"))],
        trailing: net
            .latency
            .map(|l| vec![super::StickyBit::Tag(format!("LATENCY {l:.0} MS"), if l < 80.0 { Tone::Good } else { Tone::Warn })])
            .unwrap_or_default(),
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 40.0;
        for (label, v) in [("Download", net.rx_rate), ("Upload", net.tx_rate)] {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                w::mono_label(ui, label, t.ink_soft);
                let (n, u) = fmt::net_rate_parts(v);
                w::big_value(ui, &t, &n, &format!(" {u}"), 64.0);
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if let Some(l) = net.latency {
                    w::tag(ui, &t, &format!("LATENCY {l:.0} MS"), if l < 80.0 { Tone::Good } else { Tone::Warn }, None);
                }
                w::text(
                    ui,
                    format!("{} received / {} sent", fmt::bytes(net.total_rx), fmt::bytes(net.total_tx)),
                    theme::mono(12.0),
                    t.ink_faint,
                );
            });
        });
    });

    w::card(ui, &t, "Network activity", Some("Received above, sent below"), false, |ui| {
        w::mirror_bars(ui, &t, &f.h.rx.padded(), &f.h.tx.padded(), tint, t.ink_faint, 170.0, ("Down", "Up"));
    });

    let active: Vec<&Iface> = net.interfaces.iter().filter(|i| i.up && i.kind != IfaceKind::Loopback).collect();
    let other: Vec<&Iface> = net.interfaces.iter().filter(|i| !(i.up && i.kind != IfaceKind::Loopback)).collect();
    let height = (active.len() as f32 * 130.0 + 120.0).max(340.0);
    w::row(ui, height, &[1.0, 1.0], |i, ui| match i {
        0 => {
            w::card(ui, &t, "Interfaces", Some(&format!("{} active", active.len())), true, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for i in &active {
                    interface_card(ui, &t, i);
                }
                if !other.is_empty() {
                    ui.collapsing(
                        egui::RichText::new(format!("Other interfaces ({})", other.len())).font(theme::body(12.0)).color(t.ink_soft),
                        |ui| {
                            for i in &other {
                                ui.horizontal(|ui| {
                                    w::text(ui, &i.name, theme::body(12.0), t.ink);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        w::text(ui, fmt::bytes(i.total_rx + i.total_tx), theme::mono(11.0), t.ink_faint);
                                        w::text(ui, if i.up { "Up" } else { "Down" }, theme::mono(11.0), t.ink_faint);
                                    });
                                });
                            }
                        },
                    );
                }
            });
        }
        _ => connections(ui, c, height),
    });
}

fn interface_card(ui: &mut Ui, t: &crate::theme::Theme, i: &Iface) {
    Frame::new().fill(t.raised).corner_radius(12.0).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 30.0), Sense::hover());
            let icon = match i.kind {
                IfaceKind::WiFi => Icon::Wifi,
                IfaceKind::Ethernet => Icon::Ethernet,
                _ => Icon::Network,
            };
            icon_glyph(ui.painter(), r.center(), icon, 15.0, t.ink);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                w::text(ui, &i.name, theme::medium(13.0), t.ink);
                let speed = i.link_speed.filter(|s| *s > 0).map(fmt::link_speed).unwrap_or_default();
                w::text(ui, format!("{} {}", i.kind.title(), speed).trim(), theme::mono(11.0), t.ink_faint);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                w::text(ui, format!("Up {}", fmt::net_rate(i.tx_rate)), theme::mono(12.0), t.ink_soft);
                w::text(ui, format!("Down {}", fmt::net_rate(i.rx_rate)), theme::mono(12.0), t.ink);
            });
        });
        if let Some(ip) = i.ipv4.first() {
            w::key_value(ui, t, "IPv4", ip);
        }
        if let Some(ip) = i.ipv6.first() {
            w::key_value(ui, t, "IPv6", ip);
        }
        if !i.mac.is_empty() && i.mac != "00:00:00:00:00:00" {
            w::key_value(ui, t, "MAC", &i.mac);
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum ConnFilter {
    All,
    Established,
    Listening,
}

fn connections(ui: &mut Ui, c: &mut Ctx, height: f32) {
    let t = c.t;
    let f = c.f.clone();
    let id = egui::Id::unique("conn-filter");
    let filter0 = ui
        .data(|d| d.get_temp::<u8>(id))
        .map(|v| match v {
            1 => ConnFilter::Established,
            2 => ConnFilter::Listening,
            _ => ConnFilter::All,
        })
        .unwrap_or(ConnFilter::All);
    let filter = std::cell::Cell::new(filter0);
    let mut open = None;
    let names: std::collections::HashMap<u32, &str> = f.s.procs.iter().map(|p| (p.pid, p.name.as_str())).collect();
    w::card_with(
        ui,
        &t,
        "TCP connections",
        Some(&format!("{} open, IPv4", f.conns.len())),
        true,
        |ui| {
            let mut v = filter.get();
            w::pill_picker(
                ui,
                &t,
                &mut v,
                &[(ConnFilter::All, "All"), (ConnFilter::Established, "Open"), (ConnFilter::Listening, "Listening")],
                true,
            );
            filter.set(v);
        },
        |ui| {
            if f.conns.is_empty() {
                let detail = if cfg!(any(windows, target_os = "linux")) {
                    "Waiting for the first reading."
                } else {
                    "The live TCP table is read on Windows only."
                };
                w::empty_state(ui, &t, Icon::Network, "No connections", detail);
                return;
            }
            let list: Vec<_> = f
                .conns
                .iter()
                .filter(|cn| match filter.get() {
                    ConnFilter::All => true,
                    ConnFilter::Established => cn.state == "ESTABLISHED",
                    ConnFilter::Listening => cn.state == "LISTEN",
                })
                .collect();
            egui::ScrollArea::vertical().id_salt("conns").max_height(height - 110.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for cn in list {
                    let width = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 8.0, alpha(t.ink_ghost, 0.35));
                    }
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)),
                    );
                    let tone = match cn.state {
                        "ESTABLISHED" => Tone::Good,
                        "LISTEN" => Tone::Dark,
                        _ => Tone::Neutral,
                    };
                    w::tag(&mut child, &t, cn.state, tone, Some(92.0));
                    let name =
                        names.get(&cn.pid).copied().unwrap_or(if cn.pid == 0 && !cfg!(target_os = "linux") { "System Idle" } else { "-" });
                    w::text(&mut child, name, theme::body(12.0), t.ink);
                    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        w::text(ui, &cn.remote, theme::mono(11.0), t.ink);
                        w::text(ui, &cn.local, theme::mono(11.0), t.ink_faint);
                    });
                    if cn.pid > 0 && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        open = Some(cn.pid);
                    }
                }
            });
        },
    );
    ui.data_mut(|d| d.insert_temp(id, filter.get() as u8));
    if let Some(pid) = open {
        c.show_process(pid);
    }
}
