//! The app's assets: GPUI Kit's default icons, plus the few others the app uses.

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};

// Lucide icons outside GPUI Kit's default bundle. Add any other icon the app uses here.
icon_assets!(
    ExtraIcons,
    [
        Bandage,
        Brush,
        Columns2,
        Crop,
        FileImage,
        FlipHorizontal2,
        FlipVertical2,
        GripVertical,
        Image,
        ImageOff,
        Lasso,
        Layers,
        LayersPlus,
        LayoutGrid,
        List,
        RectangleHorizontal,
        RectangleVertical,
        RotateCcw,
        RotateCcwSquare,
        RotateCwSquare,
        SlidersHorizontal,
        SquareDashed,
        SquaresSubtract,
        SquaresUnite,
        Trash,
        WandSparkles,
        ZoomIn,
        ZoomOut
    ]
);

/// GPUI Kit's default icon bundle and the extra icons, as one asset source.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = ExtraIcons.list(path)?;
        paths.extend(Assets.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName;

    use super::*;

    #[test]
    fn has_the_default_icons_and_the_extra_ones() {
        for icon in [
            IconName::Bandage,
            IconName::Brush,
            IconName::Columns2,
            IconName::Crop,
            IconName::File,
            IconName::FileImage,
            IconName::FlipHorizontal2,
            IconName::FlipVertical2,
            IconName::RectangleHorizontal,
            IconName::RectangleVertical,
            IconName::RotateCcwSquare,
            IconName::RotateCwSquare,
            IconName::Folder,
            IconName::Image,
            IconName::ImageOff,
            IconName::Lasso,
            IconName::Layers,
            IconName::LayoutGrid,
            IconName::List,
            IconName::RotateCcw,
            IconName::SlidersHorizontal,
            IconName::Eye,
            IconName::Trash,
            IconName::WandSparkles,
            IconName::ZoomIn,
            IconName::ZoomOut,
        ] {
            let path = icon.path();
            let svg = AppAssets.load(&path).unwrap();
            assert!(svg.is_some_and(|svg| svg.starts_with(b"<svg")), "{path}");
        }
    }
}
