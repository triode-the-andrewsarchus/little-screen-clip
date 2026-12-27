//! A physical selection is independent of its signal profile.
//! Wire ranges are per contact variant. A generic outline establishes no rating.
use crate::model::Gender;

#[derive(Clone, Copy, Debug)]
pub struct Product {
    pub make: &'static str,
    pub housing: &'static str,
    pub mate: &'static str,
    pub contact: &'static str,
    pub awg: Option<(u8, u8)>,
    pub fitting: &'static str,
    pub mounting: &'static str,
    pub source: &'static str,
}

pub fn product(id: &str, gender: Gender) -> Option<Product> {
    let plug = gender == Gender::Plug;
    let pair = |a, b| if plug { (a, b) } else { (b, a) };
    let (make, (housing, mate), contact, awg, fitting, mounting, source) = match id {
        "jst_ph2" => (
            "JST",
            pair("PHR-2", "B2B-PH-K-S"),
            "SPH-002T-P0.5S",
            Some((24, 30)),
            "",
            "2.00 mm pitch · top entry",
            "https://www.jst-mfg.com/product/pdf/eng/ePH.pdf",
        ),
        "jst_xh2" => (
            "JST",
            pair("XHP-2", "B2B-XH-A"),
            "SXH-001T-P0.6",
            Some((22, 28)),
            "",
            "2.50 mm pitch · top entry",
            "https://www.jst-mfg.com/product/pdf/eng/eXH.pdf",
        ),
        "jst_sh2" => (
            "JST",
            pair("SHR-02V-S", "BM02B-SRSS-TB"),
            "SSH-003T-P0.2-H",
            Some((28, 32)),
            "",
            "1.00 mm pitch · surface mount",
            "https://www.jst-mfg.com/product/pdf/eng/eSH.pdf",
        ),
        "dt2" => (
            "TE DEUTSCH",
            pair("DT06-2S", "DT04-2P"),
            pair("0462-201-16141", "0460-202-16141").0,
            Some((16, 20)),
            pair("W2S", "W2P").0,
            "Size 16 · inline",
            pair(
                "https://www.te.com/en/product-DT06-2S.html",
                "https://www.te.com/en/product-DT04-2P.html",
            )
            .0,
        ),
        "microfit2" => (
            "Molex",
            pair("430250200", "430200200"),
            if plug { "430300007" } else { "" },
            plug.then_some((20, 24)),
            "",
            "3.00 mm pitch · dual row",
            "https://www.molex.com/en-us/products/part-detail/430250200",
        ),
        "xlr_3" => (
            "Neutrik",
            pair("NC3MXX", "NC3FXX"),
            "",
            None,
            "",
            "Cable · solder",
            pair(
                "https://www.neutrik.com/en/product/nc3mxx",
                "https://www.neutrik.com/en/product/nc3fxx",
            )
            .0,
        ),
        _ => return None,
    };
    let header = make == "JST" && !plug;
    Some(Product {
        make,
        housing,
        mate,
        contact: if header { "" } else { contact },
        awg: if header { None } else { awg },
        fitting,
        mounting,
        source,
    })
}

pub const ACCESSORIES: &[&str] = &[
    "Heat shrink",
    "Split loom",
    "Braided sleeve",
    "Ferrule",
    "Seal",
    "Backshell",
    "Cable gland",
    "Ring terminal",
    "Splice sleeve",
    "Identification label",
    "Strain relief",
    "Cavity plug",
    "Cable tie",
];

use crate::{
    catalog::connectors,
    model::{ConnectorDef, GenderLabels, PinShape},
    project::{Item, pin_text},
    wireviz::Connector,
};

fn designation(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Suggest a drawing only for an unambiguous type and a complete, one-to-one
/// cavity match. Never infer a current rating, signal profile or bill of
/// materials from a wire label. The caller must explicitly apply a binding.
pub fn suggestion(c: &Connector, stored: &Item) -> Option<Item> {
    if stored.splice || !stored.part.is_empty() {
        return None;
    }
    let mut name = designation(c.description.as_ref()?);
    let sex = [
        ("receptacle", Gender::Receptacle),
        ("socket", Gender::Receptacle),
        ("female", Gender::Receptacle),
        ("male", Gender::Plug),
        ("jack", Gender::Receptacle),
        ("plug", Gender::Plug),
    ]
    .into_iter()
    .find_map(|(word, g)| {
        let stem = name.strip_suffix(word)?.to_owned();
        name = stem;
        Some(g)
    });
    let mut candidates = connectors().iter().filter(|d| {
        (designation(d.short_name) == name || designation(d.id) == name) && complete_match(c, d)
    });
    let def = candidates.next()?;
    if candidates.next().is_some() || (sex.is_some() && def.gender_labels != GenderLabels::STANDARD)
    {
        return None;
    }
    Some(Item {
        part: def.id.into(),
        plug: sex.unwrap_or(def.canonical_gender) == Gender::Plug,
        ..stored.clone()
    })
}

fn complete_match(c: &Connector, def: &ConnectorDef) -> bool {
    let mut ids: std::collections::HashSet<_> = def
        .pins
        .iter()
        .filter(|p| p.shape != PinShape::MissingKey)
        .map(|p| p.number)
        .collect();
    ids.len() == c.pins.len() && c.pins.iter().all(|p| ids.remove(pin_text(&p.id).as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wireviz::{self, PinId};

    #[test]
    fn exact_types_can_preview_distinct_mating_ends_without_binding_checks() {
        let mut h = wireviz::parse(crate::examples::EXAMPLES[0].1).unwrap();
        let item = Item::default();
        let hint = |c: &Connector| suggestion(c, &item);
        let [socket, plug] = [
            hint(&h.connectors[0]).unwrap(),
            hint(&h.connectors[1]).unwrap(),
        ];
        assert_eq!(socket.part, "xlr_3");
        assert_eq!(socket.gender(), Gender::Receptacle);
        assert_eq!(plug.gender(), Gender::Plug);
        assert!(socket.profile.is_empty());
        assert!(item.definition().is_none());
        let c = &mut h.connectors[0];
        c.description = Some("XLR 3 Female".into());
        assert_eq!(hint(c).unwrap().gender(), Gender::Receptacle);
        c.pins[0].id = PinId::Text("01".into());
        assert!(hint(c).is_none());
        c.pins[0].id = PinId::Text("2".into());
        assert!(hint(c).is_none());
        let insert = wireviz::parse(crate::examples::EXAMPLES[1].1).unwrap();
        assert_eq!(hint(&insert.connectors[0]).unwrap().part, "trs");
    }
}
