use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy)]
pub enum Icon {
    Grid,
    Server,
    Box,
    Layers,
    Network,
    File,
    Key,
    Drive,
    Clock,
    Shield,
    User,
    Logs,
    Terminal,
    Radio,
    Forward,
    Expand,
    Search,
    Settings,
    Panel,
    Refresh,
    Check,
    Alert,
    Error,
    Link,
    Unplug,
    Ellipsis,
    Trash,
    Menu,
}

pub fn navigation(label: &str) -> Option<Icon> {
    Some(match label {
        "Overview" | "All namespaces" | "Namespace objects" => Icon::Grid,
        "Nodes" | "DaemonSets" => Icon::Server,
        "Pods" => Icon::Box,
        "Deployments" | "StatefulSets" | "ReplicaSets" => Icon::Layers,
        "Jobs" => Icon::Check,
        "CronJobs" => Icon::Clock,
        "Services" | "Ingresses" => Icon::Network,
        "NetworkPolicies" | "Roles" | "Cluster roles" => Icon::Shield,
        "ConfigMaps" | "Storage classes" => Icon::File,
        "Secrets" => Icon::Key,
        "PVCs" | "Persistent volumes" => Icon::Drive,
        "Service accounts" => Icon::User,
        "Role bindings" | "Cluster role bindings" => Icon::Link,
        _ => return None,
    })
}

pub fn action(label: &str) -> Option<Icon> {
    Some(match label {
        "Logs" | "Operations log" | "Operations Log" => Icon::Logs,
        "Shell" => Icon::Terminal,
        "Capture…" | "Capture targets & raw logs" => Icon::Radio,
        "Port-forward" => Icon::Forward,
        "Expand" => Icon::Expand,
        "Restart" => Icon::Refresh,
        "Delete" => Icon::Trash,
        "Inspector" => Icon::Panel,
        "History & retention" | "Retention policy" => Icon::Clock,
        "Settings" => Icon::Settings,
        "Refresh contexts" | "Retry connection" => Icon::Refresh,
        "Find contexts"
        | "Ctrl K"
        | "Cmd K"
        | "Search resources & actions   Ctrl K"
        | "Search resources & actions   Cmd K" => Icon::Search,
        _ => return None,
    })
}

// from - https://github.com/lucide-icons/lucide/tree/main/icons
pub fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let scale = size / 16.0;
    let p = |x: f32, y: f32| center + Vec2::new(x - 8.0, y - 8.0) * scale;
    let stroke = Stroke::new(1.35 * scale, color);
    let line = |coords: &[(f32, f32)]| {
        for pair in coords.windows(2) {
            painter.line_segment([p(pair[0].0, pair[0].1), p(pair[1].0, pair[1].1)], stroke);
        }
    };

    let rect = |x, y, w, h| {
        painter.rect_stroke(
            Rect::from_min_max(p(x, y), p(x + w, y + h)),
            1.0,
            stroke,
            egui::StrokeKind::Inside,
        );
    };

    let circle = |x, y, r| {
        painter.circle_stroke(p(x, y), r * scale, stroke);
    };

    let dot = |x, y| {
        painter.circle_filled(p(x, y), 0.9 * scale, color);
    };

    match icon {
        Icon::Menu => {
            for y in [4., 8., 12.] {
                line(&[(2., y), (14., y)]);
            }
        },
        Icon::Grid => {
            for (x, y) in [(1., 1.), (9., 1.), (1., 9.), (9., 9.)] {
                rect(x, y, 6., 6.);
            }
        },
        Icon::Server => {
            rect(1., 2., 14., 5.);
            rect(1., 9., 14., 5.);
            dot(4., 4.5);
            dot(4., 11.5);
        },
        Icon::Box => {
            line(&[(8., 1.), (15., 5.), (15., 11.), (8., 15.), (1., 11.), (1., 5.), (8., 1.)]);
            line(&[(1., 5.), (8., 9.), (15., 5.)]);
            line(&[(8., 9.), (8., 15.)]);
        },
        Icon::Layers => {
            line(&[(1., 5.), (8., 1.), (15., 5.), (8., 9.), (1., 5.)]);
            line(&[(1., 8.), (8., 12.), (15., 8.)]);
            line(&[(1., 11.), (8., 15.), (15., 11.)]);
        },
        Icon::Network => {
            rect(5., 1., 6., 4.);
            rect(1., 11., 5., 4.);
            rect(10., 11., 5., 4.);
            line(&[(8., 5.), (8., 8.), (3.5, 8.), (3.5, 11.)]);
            line(&[(8., 8.), (12.5, 8.), (12.5, 11.)]);
        },
        Icon::File => {
            line(&[(3., 1.), (10., 1.), (14., 5.), (14., 15.), (3., 15.), (3., 1.)]);
            line(&[(10., 1.), (10., 5.), (14., 5.)]);
            line(&[(6., 9.), (11., 9.)]);
            line(&[(6., 12.), (11., 12.)]);
        },
        Icon::Key => {
            circle(5., 5., 3.5);
            line(&[(7.5, 7.5), (14.5, 14.5), (14.5, 11.), (12., 11.), (12., 8.5)]);
        },
        Icon::Drive => {
            rect(1., 8., 14., 6.);
            line(&[(1., 8.), (4., 2.), (12., 2.), (15., 8.)]);
            dot(4., 11.);
            dot(7., 11.);
        },
        Icon::Clock => {
            circle(8., 8., 6.5);
            line(&[(8., 4.), (8., 8.), (11., 10.)]);
        },
        Icon::Shield => {
            line(&[
                (8., 1.),
                (14., 3.),
                (14., 8.),
                (12., 12.),
                (8., 15.),
                (4., 12.),
                (2., 8.),
                (2., 3.),
                (8., 1.),
            ]);
            line(&[(5., 8.), (7., 10.), (11., 6.)]);
        },
        Icon::User => {
            circle(8., 4.5, 3.);
            line(&[(2., 15.), (2., 12.), (4., 10.), (12., 10.), (14., 12.), (14., 15.)]);
        },
        Icon::Logs => {
            for (y, w) in [(3., 12.), (6., 8.), (9., 12.), (12., 9.)] {
                line(&[(2., y), (2. + w, y)]);
            }
        },
        Icon::Terminal => {
            rect(1., 2., 14., 12.);
            line(&[(4., 5.), (7., 8.), (4., 11.)]);
            line(&[(9., 11.), (12., 11.)]);
        },
        Icon::Radio => {
            dot(8., 8.);
            line(&[(5., 4.), (3., 6.), (3., 10.), (5., 12.)]);
            line(&[(11., 4.), (13., 6.), (13., 10.), (11., 12.)]);
            line(&[(3., 1.), (1., 4.), (1., 12.), (3., 15.)]);
            line(&[(13., 1.), (15., 4.), (15., 12.), (13., 15.)]);
        },
        Icon::Forward => {
            line(&[(1., 5.), (14., 5.)]);
            line(&[(11., 2.), (14., 5.), (11., 8.)]);
            line(&[(15., 11.), (2., 11.)]);
            line(&[(5., 8.), (2., 11.), (5., 14.)]);
        },
        Icon::Expand => {
            line(&[(9., 2.), (14., 2.), (14., 7.)]);
            line(&[(14., 2.), (9., 7.)]);
            line(&[(7., 14.), (2., 14.), (2., 9.)]);
            line(&[(2., 14.), (7., 9.)]);
        },
        Icon::Search => {
            circle(6.5, 6.5, 4.5);
            line(&[(10., 10.), (14.5, 14.5)]);
        },
        Icon::Settings => {
            for (y, x) in [(3., 5.), (8., 11.), (13., 7.)] {
                line(&[(1., y), (x - 2., y)]);
                line(&[(x + 2., y), (15., y)]);
                circle(x, y, 2.);
            }
        },
        Icon::Panel => {
            rect(1., 2., 14., 12.);
            line(&[(10., 2.), (10., 14.)]);
        },
        Icon::Refresh => {
            line(&[(14., 6.), (12., 3.), (8., 1.5), (4., 3.), (2., 6.)]);
            line(&[(14., 2.), (14., 6.), (10., 6.)]);
            line(&[(2., 10.), (4., 13.), (8., 14.5), (12., 13.), (14., 10.)]);
            line(&[(2., 14.), (2., 10.), (6., 10.)]);
        },
        Icon::Check => {
            circle(8., 8., 6.5);
            line(&[(4.5, 8.), (7., 10.5), (11.5, 5.5)]);
        },
        Icon::Alert => {
            circle(8., 8., 6.5);
            line(&[(8., 4.), (8., 8.5)]);
            dot(8., 11.5);
        },
        Icon::Error => {
            circle(8., 8., 6.5);
            line(&[(5., 5.), (11., 11.)]);
            line(&[(11., 5.), (5., 11.)]);
        },
        Icon::Link => {
            line(&[(7., 5.), (10., 2.), (13., 2.), (15., 4.), (15., 7.), (12., 10.)]);
            line(&[(9., 11.), (6., 14.), (3., 14.), (1., 12.), (1., 9.), (4., 6.)]);
            line(&[(5., 11.), (11., 5.)]);
        },
        Icon::Ellipsis => {
            dot(3., 8.);
            dot(8., 8.);
            dot(13., 8.);
        },
        Icon::Trash => {
            line(&[(2., 4.), (14., 4.)]);
            line(&[(6., 4.), (6., 2.), (10., 2.), (10., 4.)]);
            line(&[(4., 4.), (5., 14.), (11., 14.), (12., 4.)]);
            line(&[(7., 7.), (7., 11.)]);
            line(&[(9., 7.), (9., 11.)]);
        },
        Icon::Unplug => {
            line(&[(3., 1.), (3., 5.), (7., 5.), (7., 1.)]);
            line(&[(1., 5.), (9., 5.), (9., 8.), (5., 11.), (1., 8.), (1., 5.)]);
            line(&[(5., 11.), (5., 15.)]);
            line(&[(11., 10.), (15., 14.)]);
        },
    }
}
