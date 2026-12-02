use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReleaseChannel {
    Dev,
    Beta,
    Stable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseVersion {
    numbers: [i32; 4],
    channel: ReleaseChannel,
}

impl ReleaseVersion {
    #[must_use]
    pub fn parse(text: Option<&str>) -> Option<Self> {
        let text = text?.trim();
        let text = text.split_once('+').map_or(text, |(version, _)| version);
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let (numeric, suffix) = text.split_once('-').unwrap_or((text, ""));
        let mut parts = numeric.split('.');
        let mut numbers = [0; 4];
        for number in &mut numbers {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            *number = part.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        let channel = if suffix.is_empty() {
            ReleaseChannel::Stable
        } else if suffix.eq_ignore_ascii_case("beta") {
            ReleaseChannel::Beta
        } else {
            ReleaseChannel::Dev
        };
        Some(Self { numbers, channel })
    }

    #[must_use]
    pub fn numbers(&self) -> [i32; 4] {
        self.numbers
    }

    #[must_use]
    pub fn channel(&self) -> ReleaseChannel {
        self.channel
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [year, month, day, revision] = self.numbers;
        let suffix = match self.channel {
            ReleaseChannel::Beta => "-beta",
            ReleaseChannel::Dev | ReleaseChannel::Stable => "",
        };
        write!(formatter, "{year}.{month}.{day}.{revision}{suffix}")
    }
}
