//! Field-guide entries for groups and survey cutouts.
use super::{
    super::{
        finder,
        sky::{deep_sky::Object, profiles::Library},
    },
    info::{Info, quantity},
};

pub(super) fn entry(object: &Object, library: &Library) -> Info {
    let constellation = library
        .constellation(object.direction())
        .map(finder::constellation_name)
        .unwrap_or("—");
    let mut info = Info {
        title: object.names[0].clone(),
        subtitle: object.names.get(1).map_or_else(
            || object.kind.clone(),
            |alias| format!("{}   ·   {alias}", object.kind),
        ),
        rows: vec![
            ("Constellation", constellation.into()),
            (
                if object.galaxy.is_some() {
                    "Distance today"
                } else {
                    "From Earth"
                },
                quantity(Some(object.pc * 3.26156), "ly"),
            ),
        ],
        ..Info::default()
    };
    if object.medium.is_some() || object.plasma.is_some() {
        gas_guide(&mut info, object);
    } else if let Some(g) = &object.galaxy {
        let (text, source) = galaxy_description(&info.title, &g.morph);
        info.text = text.into();
        info.rows.extend([
            ("Morphology", g.morph.clone()),
            ("Half-light radius", quantity(g.half_light, "pc")),
            (
                "Radial (Sun frame)",
                g.velocity
                    .map_or_else(|| "—".to_owned(), |v| format!("{v:+} km/s")),
            ),
            ("Model radius", quantity(Some(g.radius), "pc")),
        ]);
        for (label, value) in [
            ("Axis ratio", g.axis_ratio.map(|v| format!("{v:.2}"))),
            (
                "Position angle",
                g.axis_ratio
                    .filter(|_| g.pa != 0.)
                    .map(|_| format!("{:.1}°", g.pa)),
            ),
            (
                "Mean V brightness",
                g.mean_v.map(|v| format!("{v:.1} mag/arcsec²")),
            ),
            (
                "Stellar mass",
                g.stellar_mass.map(|v| quantity(Some(v), "× Sun")),
            ),
            (
                "Neutral hydrogen",
                g.hi_mass.map(|v| quantity(Some(v), "× Sun")),
            ),
            (
                "Metallicity [Fe/H]",
                g.metallicity.map(|v| format!("{v:+.2}")),
            ),
        ] {
            if let Some(v) = value {
                info.rows.push((label, v));
            }
        }
        let survey = if g.bar.is_some() {
            "Spitzer S⁴G"
        } else {
            "McConnachie"
        };
        let caveat =
            if g.axis_ratio.is_none() && !g.primary && g.half_light.is_none() && g.radius < 5000.
                || g.morph.starts_with('d')
                || g.morph.contains('?')
                || matches!(g.morph.as_str(), "Irr" | "Spiral")
            {
                "Highly speculative rendering. Depth and stellar detail are poorly constrained."
            } else {
                "Colors, depth and individual stars are modeled."
            };
        info.credit = format!("{survey} · {source}\n{caveat}");
    } else if let Some(members) = object.members {
        info.text = match info.title.as_str() {
            "Pleiades" => "The Seven Sisters are the bright blue stars at the heart of a much larger group. Passing dust clouds reflect their light.".into(),
            "Hyades" => "A wide group of nearby stars. Their shared motion across the sky helps separate the cluster from unrelated stars along the same line of sight.".into(),
            _ => {
                let radius = quantity(object.radius.map(|pc| pc * 3.26156), "light-years");
                format!("Astronomers used Gaia observations to identify {members} likely members. Half lie within about {radius} of the cluster center.")
            }
        };
        info.rows.extend([
            ("Candidates", members.to_string()),
            ("Extra Gaia stars", object.sample.unwrap_or(0).to_string()),
            (
                "Half-number radius",
                quantity(object.radius.map(|pc| pc * 3.26156), "ly"),
            ),
            ("Observed mass", quantity(object.mass, "× Sun")),
            ("Age", quantity(object.age, "Myr")),
        ]);
        info.credit = "Gaia DR3 · Hunt & Reffert (2024)\nG ≤ 19 · membership ≥ 50% · cluster distances where individual depth is uncertain.".into();
    } else {
        info.text = nebula(object).into();
        let data = object.survey.as_deref().unwrap_or("DSS2");
        if let Some(major) = object.major {
            info.rows.push(("Major axis", format!("{major:.2} arcmin")));
        }
        let field = object.major.unwrap_or(object.span * 60.);
        let width = 2. * object.pc * 3.26156 * (field / 120.).to_radians().tan();
        let label = if object.major.is_some() {
            "Est. width"
        } else {
            "Field width"
        };
        info.rows.push((label, quantity(Some(width), "ly")));
        if let Some(mag) = object.mag {
            info.rows.push(("Visual magnitude", format!("{mag:.1}")));
        }
        info.rows
            .push(("Image field", format!("{:.2} arcmin", object.span * 60.)));
        let credit = if data.contains("Hubble") {
            format!("{data} · north-up crop · representative colors")
        } else {
            format!("OpenNGC · {data} via CDS HiPS2FITS · enhanced colors")
        };
        info.credit = format!("{credit}\nProjected sky image at an estimated distance.");
    }
    info
}

// Descriptions for photographic fields. Sizes describe the image footprint
// when there is no catalog diameter for the structure in this particular crop.
const FIELD_NOTES: &[(&str, &str)] = &[
    (
        "Carina Nebula",
        "The dark lanes cross a stellar nursery lit by massive young stars. Find Carina core, Keyhole Nebula and Finger of God for progressively tighter Hubble views.",
    ),
    (
        "Carina core",
        "This mosaic uses Hubble detail and ground-based color. The hot stars around Trumpler 14 and 16 have carved cavities in the gas. Look for the Keyhole Nebula beside Eta Carinae.",
    ),
    (
        "Keyhole Nebula",
        "A curved wall of illuminated gas borders a dark cloud within Carina. Search for Finger of God to see the small globule silhouetted against the bright rim.",
    ),
    (
        "Finger of God",
        "A dense finger of dust blocks the light from gas behind it. Its bright edge faces the intense radiation of nearby massive stars. This close-up comes from the same Hubble mosaic as the Keyhole Nebula.",
    ),
    (
        "Pillars of Creation",
        "These columns lie in the Eagle Nebula. Starlight erodes the exposed gas, leaving denser pockets and long shadows behind them.",
    ),
    (
        "Horsehead Nebula",
        "Infrared light reveals folds in the dusty silhouette of Barnard 33 in Orion. A bright rim follows the boundary of the cloud.",
    ),
    (
        "Bubble Nebula",
        "The wind of a massive star sweeps up a shell of gas. Uneven resistance in the surrounding cloud leaves the star off center.",
    ),
    (
        "Tarantula Nebula",
        "At the heart of 30 Doradus in the Large Magellanic Cloud, the young stars of R136 drive winds into the surrounding gas.",
    ),
    (
        "Cosmic Reef",
        "The blue bubble NGC 2020 sits beside the much larger red star-forming cloud NGC 2014 in the Large Magellanic Cloud.",
    ),
    (
        "N90",
        "Young stars in the cluster NGC 602 illuminate a ridge of gas and dust in the Small Magellanic Cloud.",
    ),
    (
        "NGC 3603",
        "A compact cluster of very hot stars clears a cavity in this star-forming region. Dense ridges remain around the edge.",
    ),
    (
        "Gum 29",
        "Radiation and powerful winds from the young cluster Westerlund 2 shape the ridges and pillars of this cloud.",
    ),
    (
        "Omega Nebula front",
        "Hubble resolves ripples in a small part of the Omega Nebula. Sulfur, hydrogen and oxygen emission appear in red, green and blue.",
    ),
    (
        "Rosette Nebula",
        "The stars in NGC 2244 illuminate this flower-shaped cloud and have cleared much of the gas from its center.",
    ),
    (
        "North America Nebula",
        "Glowing hydrogen is cut by foreground dust. The outline of a dark lane resembles the Gulf of Mexico.",
    ),
    (
        "California Nebula",
        "An elongated ridge of glowing gas stretches across Perseus near the hot star Xi Persei.",
    ),
    (
        "Pacman Nebula",
        "A dark wedge cuts into the luminous gas of NGC 281. Look for small, dense globules silhouetted against the cloud.",
    ),
    (
        "Flame Nebula",
        "Dark branching lanes in Orion hide a young star cluster. Infrared observations reveal some of the stars behind the dust.",
    ),
    (
        "Crescent Nebula",
        "A fast stellar wind catches up with slower gas shed earlier by the same star. The collision lights up an intricate shell.",
    ),
    (
        "Iris Nebula",
        "Starlight scattered by grains of dust gives this reflection nebula its blue center. Dark dust surrounds the illuminated region.",
    ),
    (
        "Thor’s Helmet",
        "A massive Wolf–Rayet star blows a cavity into nearby gas. The bright curved edge traces the expanding shell.",
    ),
    (
        "Cat’s Paw Nebula",
        "Several pockets of recent star formation light up the same molecular cloud in Scorpius.",
    ),
    (
        "Eastern Veil Nebula",
        "This field shows one edge of the Cygnus Loop, where a supernova shock passes through interstellar gas. Find Veil Nebula for the modeled volume.",
    ),
    (
        "Wizard Nebula",
        "Young stars in NGC 7380 illuminate this cloud in Cepheus. Dust lanes trace the dense material that remains.",
    ),
];

fn nebula(object: &Object) -> &'static str {
    if let Some((_, note)) = FIELD_NOTES
        .iter()
        .find(|(name, _)| *name == object.names[0])
    {
        return note;
    }
    match object.names[0].as_str() {
        "Orion Nebula" => {
            "A nursery for young stars. The bright Trapezium stars light the gas around them, while infrared observations reveal structure behind the dust."
        }
        "Crab Nebula" => {
            "In 1054 observers recorded a new star bright enough to see in daylight. The expanding filaments are the debris of that explosion."
        }
        "Eagle Nebula" => {
            "The Pillars of Creation rise inside this cloud. Radiation from young stars sculpts dense columns of gas and dust."
        }
        "Lagoon Nebula" => {
            "Young stars illuminate this cloud in Sagittarius. The dark channels across its face are dust seen against the glowing gas."
        }
        "Omega Nebula" => {
            "Also called the Swan Nebula, this cloud is lit by hot stars that formed within it. Dust hides much of the young cluster in visible light."
        }
        "Trifid Nebula" => {
            "Dark dust lanes divide the bright cloud into three lobes. Nearby blue nebulosity comes from dust scattering starlight."
        }
        "Messier 78" => {
            "Dust scatters the light of nearby stars toward Earth. Shorter wavelengths scatter efficiently, giving reflection nebulae a blue cast."
        }
        "Ring Nebula" => {
            "The bright ring is a shell of gas shed by a dying star. A hot stellar remnant supplies the ultraviolet light that makes the gas glow."
        }
        "Helix Nebula" => {
            "One of the nearest planetary nebulae. Its broad apparent size lets us see the nested structure of gas shed by its central star."
        }
        "Owl Nebula" => "Two dark cavities in this glowing shell give the Owl Nebula its eyes.",
        "Little Dumbbell Nebula" => {
            "Two lobes of glowing gas extend from a star nearing the end of its life. This much smaller apparent cousin of the Dumbbell lies in Perseus."
        }
        _ => {
            "The two bright lobes trace material expelled by the central star. Ultraviolet light from the exposed stellar core keeps the surrounding gas ionized."
        }
    }
}

fn gas_guide(info: &mut Info, object: &Object) {
    if let Some(cube) = &object.medium {
        if object.pc == 0. {
            info.rows.clear();
            info.subtitle = "3D dust shell · Solar neighborhood".into();
            info.text="The Sun sits inside a cavity carved by past supernovae. Orbit the shell to see where dense clouds trace its walls and where it opens toward the Galactic halo.".into();
            info.rows.push(("Median wall distance", "≈ 170 pc".into()));
            info.credit="O’Neill et al. (2024) · Edenhofer et al.\nFalse color from the fitted shell depth, thickness and peak density.".into();
        } else {
            info.text="Dense knots and filaments trace cold gas where stars can form. Move around the cloud to see which stars lie behind it. Dust measurements constrain the large structures. Fine texture and lighting are illustrative.".into();
            let [x, y, z] = cube.size;
            info.rows.extend([
                ("Field size", format!("{x} × {y} × {z} pc")),
                ("Grid spacing", "1 pc".into()),
            ]);
            info.credit="Zucker et al. (2021) · Leike et al. (2020)\nHydrogen density in false color. The survey cutout limits the visible extent.".into();
        }
    } else {
        info.text="Hot plasma fills the space between these galaxies. The X-ray glow is strongest where the gas is densest. Its radial profile follows observations. Fine structure and colors are illustrative.".into();
        info.rows.push((
            "Model radius",
            quantity(object.radius.map(|r| r / 1e6), "Mpc"),
        ));
        info.credit =
            "Pinzke et al. (2011), Table VI · Modeled X-ray emission in false color".into();
    }
}

fn galaxy_description(name: &str, morph: &str) -> (&'static str, &'static str) {
    match name {
        "Milky Way" => (
            "The Sun lies in the Local Arm. Look along the warped disk to see the boxy central bar. Faint violet lobes depict the Fermi bubbles in false color. The halo contains old star clusters and debris stripped from neighboring galaxies.",
            "Reid et al. · Hunt & Reffert",
        ),
        "Sagittarius dSph" => (
            "The Milky Way is pulling this faint dwarf apart. The bright knot marks the region of the globular cluster M54. Its tidal wings are illustrative.",
            "Modeled tidal remnant",
        ),
        "Andromeda Galaxy" => (
            "Two offset rings of star formation encircle a boxy central bulge. The faint southeastern stream extends far behind Andromeda. Its stars likely belonged to a smaller galaxy that Andromeda disrupted.",
            "HELGA VI · Courteau et al.",
        ),
        "Triangulum Galaxy" => (
            "The older stars trace a short bar and two uneven arms. Younger stars form a much patchier pattern across the disk.",
            "PHATTER V",
        ),
        "Large Magellanic Cloud" => (
            "An off-center bar crosses a loose disk of stars. The faint blue haze leading to the Small Cloud represents the Magellanic Bridge. Its depth is illustrative.",
            "DENIS · Nidever et al.",
        ),
        "Small Magellanic Cloud" => (
            "A wing of young stars extends from the main body toward the Large Cloud. The gas bridge and trailing stream are shown in false color.",
            "DENIS · Nidever et al.",
        ),
        "Leo A" => (
            "This isolated dwarf has a compact young population embedded in an older disk. Counts of red giants reveal a faint outer halo and a steep drop near its edge.",
            "Vansevičius et al. (2004)",
        ),
        "Andromeda XXI" => (
            "This very diffuse dwarf spheroidal spreads its light over a wide patch of sky. Its stars form a faint, extended envelope.",
            "PAndAS · Martin et al.",
        ),
        "KKH 98" => (
            "Astronomers have resolved red giants and intermediate-age stars in this gas-rich dwarf irregular.",
            "Melbourne et al.",
        ),
        "NGC 4414" => (
            "Dusty lanes break up the short, patchy spiral arms of NGC 4414. Astronomers call this pattern flocculent. The Spitzer survey constrains its shape and orientation. The individual clouds are illustrative.",
            "Buta et al.",
        ),
        "M32" => (
            "A compact elliptical companion of Andromeda. A strikingly bright center sits within a much fainter envelope.",
            "Compact elliptical model",
        ),
        "NGC 205" => (
            "Also known as M110, this elongated companion of Andromeda has a bright nucleus and a small reservoir of neutral gas.",
            "Nucleated dwarf model",
        ),
        "Sextans A" => (
            "Young stars trace an unusually boxy outline in this gas-rich dwarf.",
            "Modeled stellar associations",
        ),
        _ if morph.contains("Irr") => (
            "The light is distributed unevenly. The model uses the catalog shape and available gas and stellar masses to suggest where young associations might stand out.",
            "Modeled irregular galaxy",
        ),
        _ if morph.ends_with("spiral") || morph == "Spiral" || morph == "Lenticular" => (
            "Infrared observations constrain this galaxy’s outline and central concentration. The catalog guides the arm family where available. The exact pattern and individual clouds are speculative.",
            "Buta et al. · Salo et al.",
        ),
        _ if morph.starts_with('S') => (
            "The catalog gives the position and orientation of this spiral. Its arm pattern and individual dust lanes are illustrative.",
            "Modeled spiral",
        ),
        _ => (
            "The measured light profile and apparent shape guide this model where available. The distribution of individual stars is illustrative.",
            "Modeled stellar envelope",
        ),
    }
}
