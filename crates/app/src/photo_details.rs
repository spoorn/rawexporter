//! Photo Details…: a dialog with what a photo's file and metadata say about it, read by
//! [`imangoe_core::details`]: the file, the picture, and the camera, lens and exposure.

use std::path::Path;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString, TestSupportExt as _, Window, div, px};
use imangoe_core::details::PhotoDetails;
use imangoe_core::format::ImageFormat;

use crate::browser::{format_modified, format_size, format_taken};

/// The width of the column of labels.
const LABEL_WIDTH: f32 = 150.;

/// The lines the dialog shows for the photo at `path`, by section: a title, then label and value.
pub fn lines(
    path: &Path,
    details: &PhotoDetails,
) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let mut file = vec![
        ("Name", name_of(path)),
        (
            "Folder",
            path.parent()
                .map(|folder| folder.display().to_string())
                .unwrap_or_default(),
        ),
        ("Type", type_of(details.format).to_owned()),
        ("Size", size_in_full(details.size)),
    ];
    if let Some(modified) = details.modified {
        file.push(("Modified", format_modified(modified)));
    }
    if let Some(created) = details.created {
        file.push(("Created", format_modified(created)));
    }
    if details.read_only {
        file.push(("Protected", "Yes: the file is read-only".to_owned()));
    }
    let mut picture = Vec::new();
    if let Some(info) = details.info {
        picture.push(("Dimensions", format!("{} × {}", info.width, info.height)));
        if let Some(taken) = info.taken {
            picture.push(("Date taken", format_taken(taken)));
        }
    }
    let mut sections = vec![("File", file)];
    if !picture.is_empty() {
        sections.push(("Picture", picture));
    }
    if !details.exif.is_empty() {
        sections.push(("Camera", details.exif.clone()));
    }
    sections
}

/// What a format is called, for the Type line.
fn type_of(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Arw => "Sony RAW (ARW)",
        ImageFormat::Heif => "HEIF",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Png => "PNG",
    }
}

/// A size as Explorer's Properties gives it, as `24.1 MB (25,265,152 bytes)`.
fn size_in_full(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if bytes < 1024 {
        format!("{grouped} bytes")
    } else {
        format!("{} ({grouped} bytes)", format_size(bytes))
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Opens the dialog with `details` of the photo at `path`. Esc or Close closes it.
pub fn open_dialog(path: &Path, details: &PhotoDetails, window: &mut Window, cx: &mut App) {
    let title = SharedString::from(name_of(path));
    let sections = lines(path, details);
    let label = SharedString::from(
        sections
            .iter()
            .flat_map(|(_, lines)| lines)
            .map(|(label, value)| format!("{label}: {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    window.open_dialog(cx, move |base, _, cx| {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let mut row: usize = 0;
        let sections = sections.iter().enumerate().map(|(at, (heading, lines))| {
            let rows = lines.iter().map(|(label, value)| {
                row += 1;
                h_flex()
                    .id(("photo-detail", row))
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(LABEL_WIDTH))
                            .flex_none()
                            .text_color(muted)
                            .child(*label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(SharedString::from(value.clone())),
                    )
            });
            v_flex()
                .gap_1()
                .when(at > 0, |section| {
                    section.pt_3().border_t_1().border_color(border)
                })
                .child(div().text_xs().text_color(muted).child(*heading))
                .children(rows.collect::<Vec<_>>())
        });
        base.title(div().child(title.clone()))
            .width(px(520.))
            .close_button(false)
            // Enter closes it at once, so the keys after it reach the photos again.
            .on_ok(|_, window, cx| {
                window.close_dialog(cx);
                false
            })
            .child(
                v_flex()
                    .gap_4()
                    .child(
                        v_flex()
                            .id("photo-details")
                            .test_support()
                            .aria_label(label.clone())
                            .gap_3()
                            .text_sm()
                            .children(sections.collect::<Vec<_>>()),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("photo-details-close")
                                .label("Close")
                                .primary()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use imangoe_core::info::ImageInfo;

    use super::*;

    #[test]
    fn groups_the_digits_of_a_size() {
        assert_eq!(size_in_full(0), "0 bytes");
        assert_eq!(size_in_full(1023), "1,023 bytes");
        assert_eq!(size_in_full(25_265_152), "24.1 MB (25,265,152 bytes)");
    }

    #[test]
    fn has_a_section_for_the_file_the_picture_and_the_camera() {
        let details = PhotoDetails {
            format: ImageFormat::Arw,
            size: 2048,
            modified: None,
            created: None,
            read_only: true,
            info: Some(ImageInfo {
                width: 6192,
                height: 4128,
                taken: None,
            }),
            exif: vec![("Camera", "SONY ILCE-6700".to_owned())],
        };
        let path = PathBuf::from("photos").join("DSC00001.ARW");

        let sections = lines(&path, &details);

        let titles: Vec<&str> = sections.iter().map(|(title, _)| *title).collect();
        assert_eq!(titles, ["File", "Picture", "Camera"]);
        assert_eq!(
            sections[0].1,
            [
                ("Name", "DSC00001.ARW".to_owned()),
                ("Folder", "photos".to_owned()),
                ("Type", "Sony RAW (ARW)".to_owned()),
                ("Size", "2 KB (2,048 bytes)".to_owned()),
                ("Protected", "Yes: the file is read-only".to_owned()),
            ]
        );
        assert_eq!(sections[1].1, [("Dimensions", "6192 × 4128".to_owned())]);
    }
}
