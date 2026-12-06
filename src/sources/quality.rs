//! Shared LX request tiers. A source declaration is a capability, not proof of
//! the bitrate/bit depth eventually returned by a remote server.
use super::SourcePlatform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum SourceQuality { K128 = 0, K320 = 1, Flac = 2, Flac24bit = 3 }

impl SourceQuality {
    pub fn from_lx(value: &str) -> Option<Self> {
        match value {
            "128k" => Some(Self::K128), "320k" => Some(Self::K320),
            "flac" => Some(Self::Flac), "flac24bit" => Some(Self::Flac24bit),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self { Self::K128 => "128k", Self::K320 => "320k", Self::Flac => "flac", Self::Flac24bit => "flac24bit" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::K128 => "标准 128k", Self::K320 => "高品质 320k", Self::Flac => "无损", Self::Flac24bit => "Hi-Res 无损" }
    }
    /// Existing Settings -> Audio quality: AAC / lossless / Hi-Res.
    pub fn from_audio_preferences(lossless: bool, tier: i64) -> Self {
        if !lossless { Self::K320 } else if tier >= 20 { Self::Flac24bit } else { Self::Flac }
    }
    pub(crate) fn from_runtime_tier(value: u8) -> Self {
        match value { 0 => Self::K128, 1 => Self::K320, 2 => Self::Flac, _ => Self::Flac24bit }
    }
}

impl SourcePlatform {
    pub fn highest_quality(&self) -> Option<SourceQuality> {
        self.qualitys.iter().filter_map(|q| SourceQuality::from_lx(q)).max()
    }
    pub fn select_quality(&self, requested: SourceQuality) -> SourceQuality {
        if self.qualitys.iter().any(|q| q == requested.as_str()) { requested }
        else {
            // Legacy scripts sometimes omit qualitys. Do not invent support or
            // reject them solely for this; preserve the user's requested tier.
            self.highest_quality().unwrap_or(requested)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_selection_uses_rank_not_declaration_order_and_keeps_supported_request() {
        let platform = SourcePlatform { actions: vec!["musicUrl".into()],
            qualitys: ["320k", "flac24bit", "128k", "flac", "flac", "unknown"].map(str::to_owned).to_vec() };
        assert_eq!(platform.highest_quality(), Some(SourceQuality::Flac24bit));
        for q in [SourceQuality::K128, SourceQuality::K320, SourceQuality::Flac, SourceQuality::Flac24bit] {
            assert_eq!(platform.select_quality(q), q);
        }
        let platform = SourcePlatform { qualitys: vec!["128k".into(), "320k".into()], ..Default::default() };
        assert_eq!(platform.select_quality(SourceQuality::Flac24bit), SourceQuality::K320);
        assert_eq!(platform.select_quality(SourceQuality::Flac), SourceQuality::K320);
    }
    #[test]
    fn omitted_or_unknown_qualitys_are_not_presented_as_declared_support() {
        for qualitys in [vec![], vec!["master".into()]] {
            let platform = SourcePlatform { qualitys, ..Default::default() };
            assert_eq!(platform.highest_quality(), None);
            assert_eq!(platform.select_quality(SourceQuality::Flac), SourceQuality::Flac);
        }
    }
    #[test]
    fn existing_audio_controls_map_to_lx_tiers() {
        assert_eq!(SourceQuality::from_audio_preferences(false, 20), SourceQuality::K320);
        assert_eq!(SourceQuality::from_audio_preferences(false, 10), SourceQuality::K320);
        assert_eq!(SourceQuality::from_audio_preferences(true, 15), SourceQuality::Flac);
        assert_eq!(SourceQuality::from_audio_preferences(true, 20), SourceQuality::Flac24bit);
        for (i, q) in [SourceQuality::K128, SourceQuality::K320, SourceQuality::Flac, SourceQuality::Flac24bit].into_iter().enumerate() {
            assert_eq!(SourceQuality::from_runtime_tier(i as u8), q);
            assert_eq!(SourceQuality::from_lx(q.as_str()), Some(q));
        }
    }
}
