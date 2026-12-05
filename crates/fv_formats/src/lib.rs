mod ecw;
#[cfg(any(all(windows, feature = "legacy-export"), test))]
mod legacy;
mod mrsid;
mod pcx;
mod qoi;
mod simple;

pub use ecw::EcwCodec;
pub use mrsid::MrsidCodec;
pub use pcx::PcxCodec;
pub use qoi::QoiCodec;
pub use simple::{WbmpCodec, XbmCodec, XpmCodec};

use fv_plugin_api::Codec;

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("PCX QOI XBM XPM WBMP ECW SID");

pub fn codecs() -> Vec<Box<dyn Codec>> {
    vec![
        Box::new(EcwCodec),
        Box::new(MrsidCodec),
        Box::new(PcxCodec),
        Box::new(QoiCodec),
        Box::new(XbmCodec),
        Box::new(XpmCodec),
        Box::new(WbmpCodec),
    ]
}
