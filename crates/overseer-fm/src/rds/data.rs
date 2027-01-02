// SPDX-License-Identifier: AGPL-3.0-only

//! The meaning of the groups: station name, RadioText, clock and the other data.
//! The source is the standard IEC 62106, parts 2 (2021), 4 (2018) and 6 (2023).
//!
//! The decoder does not know the data of the upper subcarriers (RDS2), and not the
//! messages of the Traffic Message Channel, which a different standard describes.

use std::collections::{BTreeMap, BTreeSet};

use super::blocks::{Block, Group};
use super::frequencies::{Alternatives, Collector, Frequency};
use super::text::{Coding, Segments};

/// The identification numbers of the applications that the decoder knows.
const RT_PLUS: u16 = 0x4BD7;
const RT_PLUS_FOR_ENHANCED: u16 = 0x4BD8;
const ENHANCED_RADIO_TEXT: u16 = 0x6552;
const LONG_FREQUENCY_LIST: u16 = 0x6365;

/// The data that a station sent. A value is `None` until it is complete.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// The programme identification (PI).
    pub identification: Option<u16>,
    /// The extended country code (ECC). Together with the first four bits of the
    /// identification, it gives the country.
    pub country_code: Option<u8>,
    /// The station name with 8 characters (PS).
    pub name: Option<String>,
    /// How frequently the station name changed. The standard does not permit this.
    pub name_changes: u32,
    /// The station name with up to 32 bytes (long PS).
    pub long_name: Option<String>,
    /// The programme type (PTY). Refer to [`programme_type`].
    pub programme_type: Option<u8>,
    /// If the programme type changes with the present part of the programme.
    pub programme_type_is_dynamic: Option<bool>,
    /// The name of the programme type (PTYN).
    pub programme_type_name: Option<String>,
    /// If the programme has traffic announcements (TP).
    pub traffic_programme: Option<bool>,
    /// If a traffic announcement is on air (TA). Its meaning is different if the
    /// station has no traffic programme.
    pub traffic_announcement: Option<bool>,
    /// The RadioText (RT).
    pub radio_text: Option<String>,
    /// The marked parts of the RadioText (RT+).
    pub radio_text_plus: Option<Tags>,
    /// The enhanced RadioText (eRT).
    pub enhanced_radio_text: Option<String>,
    /// The marked parts of the enhanced RadioText.
    pub enhanced_radio_text_plus: Option<Tags>,
    /// The last clock time (CT).
    pub clock: Option<Clock>,
    /// The alternative frequencies (AF) of the groups 0A.
    pub alternatives: Alternatives,
    /// The alternative frequencies of the application that also has the
    /// frequencies below 87.6 MHz.
    pub long_alternatives: Alternatives,
    /// The linkage actuator: if the links to other stations are active.
    pub linkage_is_active: Option<bool>,
    /// The other stations that this station gives data about (EON), with their
    /// identification.
    pub other_networks: BTreeMap<u16, Network>,
    /// The open data applications (ODA), with their identification.
    pub applications: BTreeMap<u16, Application>,
    /// The number of groups of each type: 0A, 0B, 1A and so on to 15B.
    pub groups: [u64; 32],
}

/// The data about a different station.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    /// The station name.
    pub name: Option<String>,
    /// The programme type.
    pub programme_type: Option<u8>,
    /// If the programme has traffic announcements.
    pub traffic_programme: Option<bool>,
    /// If a traffic announcement is on air.
    pub traffic_announcement: Option<bool>,
    /// The frequencies.
    pub alternatives: Alternatives,
    /// Pairs of a frequency of this station and the related frequency of the
    /// other station.
    pub related: BTreeSet<(Frequency, Frequency)>,
    /// The link between programmes that are sometimes the same.
    pub linkage: Option<Linkage>,
}

/// The link of a station to other stations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Linkage {
    /// If the stations have the same programme now.
    pub is_active: bool,
    /// If this is a link to stations with a related programme (extended generic).
    pub is_extended_generic: bool,
    /// If the link is between countries.
    pub is_international: bool,
    /// The number of the link. Stations with the same number are linked. 0 is no
    /// link.
    pub number: u16,
}

/// An open data application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Application {
    /// The group type that carries its data: 2 times the number, and 1 more for
    /// version B. The values 0, 6 and 31 have special meanings.
    pub group: u8,
    /// The 16 bits of its own data in the group 3A.
    pub message: u16,
}

/// A marked part of the RadioText.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// The type of the content. Refer to [`content_type`]. 0 is not used.
    pub content: u8,
    /// The first character.
    pub start: u8,
    /// The number of characters after the first one.
    pub more: u8,
}

/// The two marked parts of the RadioText, and the state of the present item, for
/// example a piece of music.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tags {
    /// This value changes when a new item starts.
    pub item_toggle: bool,
    /// If the item is on air now.
    pub item_is_running: bool,
    /// The marked parts.
    pub tags: [Tag; 2],
}

impl Tags {
    /// The types and the texts of the marked parts in `text`. It does not contain
    /// the parts that do not agree with the text.
    #[must_use]
    pub fn parts(&self, text: &str) -> Vec<(u8, String)> {
        let characters: Vec<char> = text.chars().collect();
        let part = |tag: &Tag| {
            let start = usize::from(tag.start);
            let part = characters.get(start..=start + usize::from(tag.more))?;
            (tag.content != 0).then(|| (tag.content, part.iter().collect()))
        };
        self.tags.iter().filter_map(part).collect()
    }
}

/// The clock time. It is correct at the end of its group, which is the start of a
/// minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// The modified Julian day in UTC, or `None` if the station does not send it.
    pub day: Option<u32>,
    /// The hour in UTC.
    pub hour: u8,
    /// The minute in UTC.
    pub minute: u8,
    /// The local time minus UTC, in minutes.
    pub offset_minutes: i16,
}

impl Clock {
    /// The year, the month and the day in UTC.
    #[must_use]
    pub fn date(&self) -> Option<(i32, u8, u8)> {
        self.day.map(date)
    }

    /// The local date, and the local hour and minute.
    #[must_use]
    pub fn local(&self) -> (Option<(i32, u8, u8)>, u8, u8) {
        let minutes =
            i32::from(self.hour) * 60 + i32::from(self.minute) + i32::from(self.offset_minutes);
        let day = self
            .day
            .and_then(|day| day.checked_add_signed(minutes.div_euclid(1440)));
        let minutes = minutes.rem_euclid(1440);
        (day.map(date), (minutes / 60) as u8, (minutes % 60) as u8)
    }
}

/// The date of a modified Julian day. Day 0 is 17 November 1858.
fn date(day: u32) -> (i32, u8, u8) {
    // The days since 1 March of the year 0. The year starts in March, so that the
    // leap day is its last day.
    let days = i64::from(day) + 678_881;
    let century = days.div_euclid(146_097);
    let in_era = days.rem_euclid(146_097);
    let year = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
    let in_year = in_era - (365 * year + year / 4 - year / 100);
    // The months from March have 153 days for each five months.
    let month = (5 * in_year + 2) / 153;
    let day = in_year - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = year + 400 * century + next;
    (year as i32, month as u8, day as u8)
}

/// A value that must come two times before the decoder uses it.
#[derive(Clone, Copy, Debug)]
struct Repeated<T>(Option<T>);

impl<T> Default for Repeated<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + PartialEq> Repeated<T> {
    fn add(&mut self, value: T, result: &mut Option<T>) {
        if self.0.replace(value) == Some(value) {
            *result = Some(value);
        }
    }
}

/// The parts of the data that are not complete.
#[derive(Clone, Debug)]
struct Parts {
    identification: Repeated<u16>,
    country_code: Repeated<u8>,
    programme_type: Repeated<u8>,
    traffic_programme: Repeated<bool>,
    traffic_announcement: Repeated<bool>,
    is_dynamic: Repeated<bool>,
    linkage: Repeated<bool>,
    name: Segments,
    long_name: Segments,
    type_name: Segments,
    type_name_flag: bool,
    radio_text: [Segments; 2],
    radio_text_flag: bool,
    enhanced_radio_text: Segments,
    tags: [Repeated<Tags>; 2],
    alternatives: Collector,
    long_alternatives: Collector,
    networks: BTreeMap<u16, NetworkParts>,
    applications: BTreeMap<u16, Repeated<Application>>,
}

#[derive(Clone, Debug)]
struct NetworkParts {
    name: Segments,
    alternatives: Collector,
}

impl Parts {
    fn new() -> Self {
        Self {
            identification: Repeated::default(),
            country_code: Repeated::default(),
            programme_type: Repeated::default(),
            traffic_programme: Repeated::default(),
            traffic_announcement: Repeated::default(),
            is_dynamic: Repeated::default(),
            linkage: Repeated::default(),
            name: Segments::new(4, 2, false),
            long_name: Segments::new(8, 4, true),
            type_name: Segments::new(2, 4, false),
            type_name_flag: false,
            // Version A has 4 characters in each group, and version B has 2.
            radio_text: [Segments::new(16, 4, true), Segments::new(16, 2, true)],
            radio_text_flag: false,
            enhanced_radio_text: Segments::new(32, 4, true),
            tags: [Repeated::default(); 2],
            alternatives: Collector::default(),
            long_alternatives: Collector::default(),
            networks: BTreeMap::new(),
            applications: BTreeMap::new(),
        }
    }
}

/// Decodes the groups of one station. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Decoder {
    data: Data,
    parts: Parts,
    /// If the station is below 87.6 MHz. Then the codes of the related frequencies
    /// have a different meaning.
    is_low: bool,
}

impl Decoder {
    /// Makes the decoder. `station_hz` is the frequency of the station.
    #[must_use]
    pub fn new(station_hz: f64) -> Self {
        Self {
            data: Data::default(),
            parts: Parts::new(),
            is_low: station_hz < 87.55e6,
        }
    }

    /// The data that the station sent.
    #[must_use]
    pub fn data(&self) -> &Data {
        &self.data
    }

    /// Adds a group.
    pub fn add(&mut self, group: &Group) {
        // A correction can be wrong, so the identification comes only from blocks
        // without errors.
        if let Block::Correct(identification) = group[0] {
            let last = self.data.identification;
            let mut new = last;
            self.parts.identification.add(identification, &mut new);
            if last.is_some() && new != last {
                // This is a different station.
                self.data = Data::default();
                self.parts = Parts::new();
            }
            self.data.identification = new;
        }
        let [_, second, third, fourth] = group.map(Block::data);
        let Some(second) = second else {
            // The group can contain a part of a frequency list.
            self.parts.alternatives.clear();
            self.parts.long_alternatives.clear();
            for network in self.parts.networks.values_mut() {
                network.alternatives.clear();
            }
            return;
        };
        let (data, parts) = (&mut self.data, &mut self.parts);
        let group = (second >> 11) as u8;
        data.groups[usize::from(group)] += 1;
        parts
            .traffic_programme
            .add(bit(second, 10), &mut data.traffic_programme);
        parts
            .programme_type
            .add((second >> 5 & 31) as u8, &mut data.programme_type);

        let application = data
            .applications
            .iter()
            .find(|(_, application)| application.group == group && !matches!(group, 0 | 6 | 31))
            .map(|(&identification, _)| identification);
        // The number of the group type, and if it is version B.
        match (group >> 1, group & 1 == 1) {
            (0, is_b) => self.basic(second, third.filter(|_| !is_b), fourth, is_b),
            (1, false) => self.labelling(third),
            (2, is_b) => self.radio_text(second, third, fourth, is_b),
            (3, false) => self.application(second, third, fourth),
            (4, false) => self.clock(second, third, fourth),
            (10, false) => self.type_name(second, third, fourth),
            (14, is_b) => self.network(second, third, fourth, is_b),
            (15, false) => {
                if let (Some(third), Some(fourth)) = (third, fourth) {
                    let number = usize::from(second & 7);
                    let text =
                        self.parts
                            .long_name
                            .add(number, &bytes(third, fourth), Coding::Utf8);
                    replace(&mut self.data.long_name, text);
                }
                self.announcement(second);
            }
            (15, true) => {
                self.announcement(second);
                self.identifier(second);
            }
            _ => {}
        }
        if let (Some(identification), Some(third), Some(fourth)) = (application, third, fourth) {
            self.application_data(identification, second, third, fourth);
        }
    }

    /// The groups 0A and 0B.
    fn basic(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>, is_b: bool) {
        self.announcement(second);
        self.identifier(second);
        let (data, parts) = (&mut self.data, &mut self.parts);
        match third {
            Some(third) => parts
                .alternatives
                .add(third.to_be_bytes().map(u16::from), &mut data.alternatives),
            None if !is_b => parts.alternatives.clear(),
            None => {}
        }
        if let Some(fourth) = fourth {
            let number = usize::from(second & 3);
            let text = parts.name.add(number, &fourth.to_be_bytes(), Coding::Basic);
            if let (Some(new), Some(last)) = (&text, &data.name) {
                data.name_changes += u32::from(new != last);
            }
            if text.is_some() {
                data.name = text;
            }
        }
    }

    fn announcement(&mut self, second: u16) {
        self.parts
            .traffic_announcement
            .add(bit(second, 4), &mut self.data.traffic_announcement);
    }

    /// The decoder identification. Only the bit of the segment 0 has a use.
    fn identifier(&mut self, second: u16) {
        if second & 3 == 0 {
            self.parts
                .is_dynamic
                .add(bit(second, 2), &mut self.data.programme_type_is_dynamic);
        }
    }

    /// The group 1A.
    fn labelling(&mut self, third: Option<u16>) {
        let Some(third) = third else { return };
        let (data, parts) = (&mut self.data, &mut self.parts);
        parts
            .linkage
            .add(bit(third, 15), &mut data.linkage_is_active);
        if third >> 12 & 7 == 0 {
            parts.country_code.add(third as u8, &mut data.country_code);
        }
    }

    /// The groups 2A and 2B.
    fn radio_text(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>, is_b: bool) {
        let parts = &mut self.parts;
        let flag = bit(second, 4);
        if flag != parts.radio_text_flag {
            parts.radio_text_flag = flag;
            parts.radio_text.iter_mut().for_each(Segments::clear);
        }
        let number = usize::from(second & 15);
        let text = match (is_b, third, fourth) {
            (true, _, Some(fourth)) => {
                parts.radio_text[1].add(number, &fourth.to_be_bytes(), Coding::Basic)
            }
            (false, Some(third), Some(fourth)) => {
                parts.radio_text[0].add(number, &bytes(third, fourth), Coding::Basic)
            }
            _ => None,
        };
        replace(&mut self.data.radio_text, text);
    }

    /// The group 3A.
    fn application(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>) {
        let (Some(message), Some(identification)) = (third, fourth) else {
            return;
        };
        let application = Application {
            group: (second & 31) as u8,
            message,
        };
        let mut result = None;
        let parts = self.parts.applications.entry(identification).or_default();
        parts.add(application, &mut result);
        if let Some(application) = result {
            self.data.applications.insert(identification, application);
        }
    }

    /// The group 4A.
    fn clock(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>) {
        let (Some(third), Some(fourth)) = (third, fourth) else {
            return;
        };
        let day = u32::from(second & 3) << 15 | u32::from(third >> 1);
        let hour = ((third & 1) << 4 | fourth >> 12) as u8;
        let minute = (fourth >> 6 & 63) as u8;
        if hour > 23 || minute > 59 {
            return;
        }
        let offset = 30 * (fourth & 31) as i16;
        self.data.clock = Some(Clock {
            day: (day != 0).then_some(day),
            hour,
            minute,
            offset_minutes: if bit(fourth, 5) { -offset } else { offset },
        });
    }

    /// The group 10A.
    fn type_name(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>) {
        let parts = &mut self.parts;
        let flag = bit(second, 4);
        if flag != parts.type_name_flag {
            parts.type_name_flag = flag;
            parts.type_name.clear();
        }
        if let (Some(third), Some(fourth)) = (third, fourth) {
            let number = usize::from(second & 1);
            let text = parts
                .type_name
                .add(number, &bytes(third, fourth), Coding::Basic);
            replace(&mut self.data.programme_type_name, text);
        }
    }

    /// The groups 14A and 14B.
    fn network(&mut self, second: u16, third: Option<u16>, fourth: Option<u16>, is_b: bool) {
        // Without the identification, the data has no use.
        let Some(identification) = fourth else { return };
        let network = self.data.other_networks.entry(identification).or_default();
        network.traffic_programme = Some(bit(second, 4));
        if is_b {
            network.traffic_announcement = Some(bit(second, 3));
            return;
        }
        let parts = self
            .parts
            .networks
            .entry(identification)
            .or_insert_with(|| NetworkParts {
                name: Segments::new(4, 2, false),
                alternatives: Collector::default(),
            });
        let Some(third) = third else {
            parts.alternatives.clear();
            return;
        };
        let [a, b] = third.to_be_bytes();
        let fm =
            |code: u8, is_low: bool| Frequency::fm(u16::from(code) + if is_low { 256 } else { 0 });
        let variant = second & 15;
        match variant {
            0..=3 => {
                let text = parts.name.add(usize::from(variant), &[a, b], Coding::Basic);
                replace(&mut network.name, text);
            }
            4 => {
                // The codes for the number of frequencies are the same in each band.
                let code = |code: u8| match code {
                    1..=204 if self.is_low => u16::from(code) + 256,
                    _ => u16::from(code),
                };
                parts
                    .alternatives
                    .add([code(a), code(b)], &mut network.alternatives);
            }
            5..=10 => {
                let other = match variant {
                    9 => (b != 0).then_some(Frequency::LfMf(b)),
                    10 => fm(b, !self.is_low),
                    _ => fm(b, self.is_low),
                };
                if let (Some(tuned), Some(other)) = (fm(a, self.is_low), other) {
                    network.related.insert((tuned, other));
                }
            }
            12 => {
                network.linkage = Some(Linkage {
                    is_active: bit(third, 15),
                    is_extended_generic: bit(third, 14),
                    is_international: bit(third, 12),
                    number: third & 0xFFF,
                });
            }
            13 => {
                network.programme_type = Some((third >> 11) as u8);
                network.traffic_announcement = Some(bit(third, 0));
            }
            _ => {}
        }
    }

    /// The groups of the open data applications.
    fn application_data(&mut self, identification: u16, second: u16, third: u16, fourth: u16) {
        let (data, parts) = (&mut self.data, &mut self.parts);
        match identification {
            RT_PLUS => parts.tags[0].add(tags(second, third, fourth), &mut data.radio_text_plus),
            RT_PLUS_FOR_ENHANCED => parts.tags[1].add(
                tags(second, third, fourth),
                &mut data.enhanced_radio_text_plus,
            ),
            ENHANCED_RADIO_TEXT => {
                let message = data.applications[&identification].message;
                let coding = if bit(message, 0) {
                    Coding::Utf8
                } else {
                    Coding::Ucs2
                };
                let number = usize::from(second & 31);
                let text = parts
                    .enhanced_radio_text
                    .add(number, &bytes(third, fourth), coding);
                replace(&mut data.enhanced_radio_text, text);
            }
            LONG_FREQUENCY_LIST => {
                let low = bytes(third, fourth).map(u16::from);
                // The highest bits of the four codes are the bits 3 to 0.
                let code = |n: usize| u16::from(bit(second, 3 - n as u32)) << 8 | low[n];
                for pair in [[0, 1], [2, 3]] {
                    parts
                        .long_alternatives
                        .add(pair.map(code), &mut data.long_alternatives);
                }
            }
            _ => {}
        }
    }
}

fn bit(value: u16, number: u32) -> bool {
    value >> number & 1 == 1
}

fn bytes(third: u16, fourth: u16) -> [u8; 4] {
    let ([a, b], [c, d]) = (third.to_be_bytes(), fourth.to_be_bytes());
    [a, b, c, d]
}

fn replace(text: &mut Option<String>, new: Option<String>) {
    if new.is_some() {
        *text = new;
    }
}

/// The two tags of an RT+ group. They are the last 35 bits of the group.
fn tags(second: u16, third: u16, fourth: u16) -> Tags {
    let bits = u64::from(second) << 32 | u64::from(third) << 16 | u64::from(fourth);
    let field = |start: u32, length: u32| (bits >> start & ((1 << length) - 1)) as u8;
    Tags {
        item_toggle: bit(second, 4),
        item_is_running: bit(second, 3),
        tags: [
            Tag {
                content: field(29, 6),
                start: field(23, 6),
                more: field(17, 6),
            },
            Tag {
                content: field(11, 6),
                start: field(5, 6),
                more: field(0, 5),
            },
        ],
    }
}

/// The English name of a programme type (PTY) in the RDS standard. North America
/// uses a different list.
///
/// # Panics
///
/// If the code is more than 31.
#[must_use]
pub fn programme_type(code: u8) -> &'static str {
    const NAMES: [&str; 32] = [
        "no type",
        "News",
        "Current affairs",
        "Information",
        "Sport",
        "Education",
        "Drama",
        "Culture",
        "Science",
        "Varied speech",
        "Pop music",
        "Rock music",
        "Easy listening",
        "Light classical music",
        "Serious classical music",
        "Other music",
        "Weather",
        "Finance",
        "Children's programmes",
        "Social affairs",
        "Religion",
        "Phone-in",
        "Travel",
        "Leisure",
        "Jazz music",
        "Country music",
        "National music",
        "Oldies music",
        "Folk music",
        "Documentary",
        "Alarm test",
        "Alarm",
    ];
    NAMES[usize::from(code)]
}

/// The name of a content type of RT+ in the standard.
#[must_use]
pub fn content_type(code: u8) -> &'static str {
    const NAMES: [&str; 64] = [
        "DUMMY_CLASS",
        "ITEM.TITLE",
        "ITEM.ALBUM",
        "ITEM.TRACKNUMBER",
        "ITEM.ARTIST",
        "ITEM.COMPOSITION",
        "ITEM.MOVEMENT",
        "ITEM.CONDUCTOR",
        "ITEM.COMPOSER",
        "ITEM.BAND",
        "ITEM.COMMENT",
        "ITEM.GENRE",
        "INFO.NEWS",
        "INFO.NEWS.LOCAL",
        "INFO.STOCKMARKET",
        "INFO.SPORT",
        "INFO.LOTTERY",
        "INFO.HOROSCOPE",
        "INFO.DAILY_DIVERSION",
        "INFO.HEALTH",
        "INFO.EVENT",
        "INFO.SCENE",
        "INFO.CINEMA",
        "INFO.TV",
        "INFO.DATE_TIME",
        "INFO.WEATHER",
        "INFO.TRAFFIC",
        "INFO.ALARM",
        "INFO.ADVERTISEMENT",
        "INFO.URL",
        "INFO.OTHER",
        "STATIONNAME.SHORT",
        "STATIONNAME.LONG",
        "PROGRAMME.NOW",
        "PROGRAMME.NEXT",
        "PROGRAMME.PART",
        "PROGRAMME.HOST",
        "PROGRAMME.EDITORIAL_STAFF",
        "PROGRAMME.FREQUENCY",
        "PROGRAMME.HOMEPAGE",
        "PROGRAMME.SUBCHANNEL",
        "PHONE.HOTLINE",
        "PHONE.STUDIO",
        "PHONE.OTHER",
        "SMS.STUDIO",
        "SMS.OTHER",
        "EMAIL.HOTLINE",
        "EMAIL.STUDIO",
        "EMAIL.OTHER",
        "MMS.OTHER",
        "CHAT",
        "CHAT.CENTRE",
        "VOTE.QUESTION",
        "VOTE.CENTRE",
        "reserved",
        "reserved",
        "private",
        "private",
        "private",
        "PLACE",
        "APPOINTMENT",
        "IDENTIFIER",
        "PURCHASE",
        "GET_DATA",
    ];
    NAMES[usize::from(code & 63)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI: u16 = 0xC123;

    fn decode(groups: &[[u16; 4]]) -> Data {
        let mut decoder = Decoder::new(104.5e6);
        for group in groups {
            decoder.add(&group.map(Block::Correct));
        }
        decoder.data.clone()
    }

    fn word(bytes: &[u8]) -> u16 {
        u16::from_be_bytes([bytes[0], bytes[1]])
    }

    /// The groups of a text with 4 bytes in each group.
    fn text(header: u16, text: &[u8]) -> Vec<[u16; 4]> {
        let chunks = text.as_chunks::<4>().0.iter().enumerate();
        chunks
            .map(|(n, x)| [PI, header | n as u16, word(x), word(&x[2..])])
            .collect()
    }

    #[test]
    fn the_basic_data_is_correct() {
        // PTY 10, TP, TA, and the bit of the dynamic PTY in the segment 0.
        let header = 0x0400 | 10 << 5 | 1 << 4;
        let name = b"R\x81dio 1 ";
        let groups: Vec<_> = (0..8_u16)
            .map(|n| {
                let n = n % 4;
                let dynamic = u16::from(n == 0) << 2;
                let pair = &name[2 * usize::from(n)..];
                [PI, header | dynamic | n, 0xE0CD, word(pair)]
            })
            .chain([[PI, 0x1000, 0x80A2, 0]; 2])
            .collect();
        let data = decode(&groups);
        assert_eq!(data.identification, Some(PI));
        assert_eq!(data.name.as_deref(), Some("Ràdio 1 "));
        assert_eq!(data.name_changes, 0);
        assert_eq!(data.programme_type_is_dynamic, Some(true));
        assert_eq!(data.traffic_announcement, Some(true));
        assert_eq!(data.alternatives.list, Some(vec![]));
        assert_eq!(data.country_code, Some(0xA2));
        assert_eq!(data.linkage_is_active, Some(true));
        assert_eq!((data.groups[0], data.groups[2]), (8, 2));
        // The groups 1A had the programme type 0.
        assert_eq!(data.programme_type, Some(0));
        let data = decode(&groups[..8]);
        assert_eq!(data.programme_type, Some(10));
        assert_eq!(data.traffic_programme, Some(true));
        // One group is not sufficient.
        assert_eq!(decode(&groups[..1]).identification, None);
    }

    #[test]
    fn a_different_station_removes_all_the_data() {
        let mut groups = text(0x2000, b"Hello \r ");
        groups.extend([[0xC124, 0x1000, 0, 0]; 2]);
        let data = decode(&groups);
        assert_eq!(data.identification, Some(0xC124));
        assert_eq!(data.radio_text, None);
    }

    #[test]
    fn the_clock_is_correct() {
        // 6 September 1982 is the day 45218.
        let clock = |day: u32, hour: u16, minute: u16, offset: u16| {
            let third = (day << 1) as u16 | hour >> 4;
            let fourth = hour << 12 | minute << 6 | offset;
            decode(&[[PI, 0x4000 | (day >> 15) as u16, third, fourth]]).clock
        };
        let result = clock(45_218, 1, 59, 0x26).unwrap();
        assert_eq!(result.date(), Some((1982, 9, 6)));
        // 3 hours less than UTC.
        assert_eq!(result.offset_minutes, -180);
        assert_eq!(result.local(), (Some((1982, 9, 5)), 22, 59));
        let result = clock(61_406, 23, 0, 11).unwrap();
        assert_eq!(result.local(), (Some((2027, 1, 2)), 4, 30));
        assert_eq!(clock(0, 12, 0, 0).unwrap().date(), None);
        assert_eq!(clock(61_406, 24, 0, 0), None);
        assert_eq!(clock(61_406, 23, 60, 0), None);
    }

    #[test]
    fn the_dates_agree_with_the_calendar() {
        // Day by day from 1 March 1900 to 28 February 2100.
        let (mut year, mut month, mut day) = (1900, 3, 1);
        for number in 15_079..=88_127 {
            assert_eq!(date(number), (year, month, day), "{number}");
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let length = match month {
                2 => 28 + u8::from(is_leap),
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            day += 1;
            if day > length {
                (month, day) = (month + 1, 1);
            }
            if month > 12 {
                (year, month) = (year + 1, 1);
            }
        }
        assert_eq!((year, month, day), (2100, 3, 1));
    }

    #[test]
    fn radio_text_plus_marks_the_title_and_the_artist() {
        // The example of the standard.
        let message = b"You are listening to 'House of the rising sun' by Eric Burdon\r  ";
        let mut groups = text(0x2000, message);
        // The application uses the group 11A.
        groups.extend([[PI, 0x3000 | 11 << 1, 0, RT_PLUS]; 2]);
        let bits: u64 = 1 << 35 | 1 << 29 | 22 << 23 | 22 << 17 | 4 << 11 | 50 << 5 | 10;
        let group = [
            PI,
            0xB000 | (bits >> 32) as u16,
            (bits >> 16) as u16,
            bits as u16,
        ];
        groups.extend([group; 2]);
        let data = decode(&groups);
        let tags = data.radio_text_plus.unwrap();
        assert!(tags.item_is_running && !tags.item_toggle);
        let parts = tags.parts(data.radio_text.as_ref().unwrap());
        let expected = [(1, "House of the rising sun"), (4, "Eric Burdon")];
        assert_eq!(parts, expected.map(|(n, text)| (n, text.to_owned())));
        assert_eq!(content_type(4), "ITEM.ARTIST");
        // The tags can be older than the text.
        assert_eq!(tags.parts("short"), []);
    }

    #[test]
    fn the_other_texts_are_correct() {
        let mut groups = text(0xF000, "Rádio São João\r\r".as_bytes());
        groups.truncate(4);
        groups.extend(text(0xF000, "Rádio São João\r\r\r\r\r".as_bytes()));
        groups.extend(text(0xA000, b"Football"));
        groups.extend([[PI, 0x3000 | 12 << 1, 1, ENHANCED_RADIO_TEXT]; 2]);
        groups.extend(text(0xC000, "Olá ☺\r\r\r\r".as_bytes()));
        let data = decode(&groups);
        assert_eq!(data.long_name.as_deref(), Some("Rádio São João"));
        assert_eq!(data.programme_type_name.as_deref(), Some("Football"));
        assert_eq!(data.enhanced_radio_text.as_deref(), Some("Olá ☺"));
        // Version B has 2 characters in each group, and the identification in the
        // block 3.
        let groups: Vec<_> = [b"Hi", b"! ", b"\r "]
            .iter()
            .enumerate()
            .map(|(n, x)| [PI, 0x2800 | n as u16, PI, word(*x)])
            .collect();
        assert_eq!(decode(&groups).radio_text.as_deref(), Some("Hi! "));
    }

    #[test]
    fn a_missing_group_stops_a_frequency_list() {
        let mut decoder = Decoder::new(104.5e6);
        let first = [PI, 0, 227 << 8 | 10, 0].map(Block::Correct);
        let second = [PI, 0, 20 << 8 | 30, 0].map(Block::Correct);
        let expected = Some(vec![
            Frequency::Fm(885),
            Frequency::Fm(895),
            Frequency::Fm(905),
        ]);
        decoder.add(&first);
        decoder.add(&[Block::Wrong; 4]);
        decoder.add(&second);
        assert_eq!(decoder.data().alternatives.list, None);
        decoder.add(&first);
        decoder.add(&second);
        assert_eq!(decoder.data().alternatives.list, expected);
    }

    #[test]
    fn the_frequencies_below_88_mhz_are_correct() {
        let mut groups = vec![[PI, 0x3000 | 13 << 1, 0, LONG_FREQUENCY_LIST]; 2];
        // Three frequencies: 76.1 MHz (377), 104.5 MHz (170), 87.5 MHz (491).
        let high = 0b0101;
        groups.push([PI, 0xD000 | high, 227 << 8 | 121, 170 << 8 | 235]);
        let list = decode(&groups).long_alternatives.list.unwrap();
        assert_eq!(list, [761, 1045, 875].map(Frequency::Fm));
    }

    #[test]
    fn the_other_networks_are_correct() {
        const OTHER: u16 = 0xC456;
        let group = |variant: u16, third: u16| [PI, 0xE010 | variant, third, OTHER];
        let groups = [
            group(0, word(b"Ne")),
            group(1, word(b"ws")),
            group(2, word(b" F")),
            group(3, word(b"M ")),
            group(4, 226 << 8 | 10),
            group(4, 20 << 8 | 205),
            group(5, 170 << 8 | 100),
            group(9, 170 << 8 | 20),
            // The other band: 76.4 MHz.
            group(10, 170 << 8 | 124),
            group(12, 0x8123),
            group(13, 1 << 11),
            [PI, 0xE818, PI, OTHER],
        ];
        let data = decode(&groups);
        let network = &data.other_networks[&OTHER];
        assert_eq!(network.name.as_deref(), Some("News FM "));
        assert_eq!(network.programme_type, Some(1));
        assert_eq!(network.traffic_programme, Some(true));
        assert_eq!(network.traffic_announcement, Some(true));
        let list = network.alternatives.list.as_ref().unwrap();
        assert_eq!(*list, [885, 895].map(Frequency::Fm));
        let tuned = Frequency::Fm(1045);
        let related = [
            (tuned, Frequency::Fm(764)),
            (tuned, Frequency::Fm(975)),
            (tuned, Frequency::LfMf(20)),
        ];
        assert_eq!(network.related, BTreeSet::from(related));
        let linkage = network.linkage.unwrap();
        assert!(linkage.is_active && !linkage.is_extended_generic);
        assert!(!linkage.is_international);
        assert_eq!(linkage.number, 0x123);
    }
}
