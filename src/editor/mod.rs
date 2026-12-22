//! Fenêtres d'édition des plugins (interface graphique fournie par le plugin).

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::EditorWindow;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::EditorWindow;

#[cfg(not(any(windows, target_os = "macos")))]
mod stub {
    use std::sync::Arc;

    use crate::vst::plugin::SlotFlags;
    use anyhow::{bail, Result};
    use vst3::ComPtr;
    use vst3::Steinberg::Vst::IEditController;

    pub struct EditorWindow;

    impl EditorWindow {
        pub fn open(_c: &ComPtr<IEditController>, _flags: &Arc<SlotFlags>, _title: &str, _owner: Option<isize>) -> Result<EditorWindow> {
            bail!("l'affichage des interfaces de plugins n'existe que sous Windows et sur Mac")
        }
        pub fn is_closed(&self) -> bool {
            true
        }
        pub fn focus(&self) {}
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub use stub::EditorWindow;
