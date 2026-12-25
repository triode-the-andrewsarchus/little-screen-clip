# Drum calibration

The [comparison procedure](drums-dev.md) measures the same signal windows on recordings and offline renders. These comparisons test specific aspects of the sound. They cannot separate instrument construction from the player, room, microphone placement or processing. All recordings and product photos stay outside the repository.

## Custom percussion

The tests in `voice/percussion.rs` exercise the resonator before microphones, room, console or master protection. At 48 kHz the test strikes each region in order at 0.72 strength and records 100 ms per strike. Earlier notes continue vibrating. The peak includes impact sound and the RMS column measures only the resonant body. These are linear floating-point levels. A peak above one is possible before the master stage. Mode zero identifies the first configured resonance, which can be an air mode or the smaller of two heads.

| Factory construction | Mode zero (Hz) | Peak | Body RMS |
| --- | ---: | ---: | ---: |
| Gong | 95.8 | 0.210 | 0.1034 |
| Bongos | 349.4 | 0.566 | 0.1260 |
| Djembe | 179.0 | 0.381 | 0.1453 |
| Cabasa | 1974.8 | 0.177 | 0.0324 |
| Cajón | 78.8 | 0.680 | 0.1738 |
| Claves | 2166.6 | 0.529 | 0.1028 |
| Cowbell | 683.3 | 0.758 | 0.1093 |
| Handpan | 146.8 | 0.940 | 0.2660 |
| Steel tongues | 146.8 | 1.832 | 0.4118 |
| Wood block | 476.0 | 0.566 | 0.1118 |
| Wood tongues | 146.8 | 0.676 | 0.2344 |
| Xylophone | 261.6 | 1.013 | 0.2423 |
| Vibraphone | 261.6 | 1.310 | 0.2882 |

A separate test starts each pitched field from rest and projects its rendered body onto the target and both adjacent semitones from 20 to 200 ms. All 53 fields exceeded a 2× amplitude ratio against both neighbors. Additional tests check how the drumhead responds to tension, how bar and tube poles separate with 10% longer tubes, whether a second note preserves the first field’s motion, and whether damping stops future bead strikes. These are regression checks. The first damping test exposed continuing cabasa impacts after a choke. Choking now stops the bead excitation and damps the existing cylinder motion. The initial lossless tube calculation also overdamped the bar as coupling approached zero. The revised calculation uses both complex poles and follows the one nearest the uncoupled bar, including cases where the tube rings longer. The product comparisons below use public demos. Validation with measured microphone locations and fully specified construction remains open.

### Recording comparisons

The [reference manifest](../../scripts/drum_percussion.csv) lists 35 excerpts from 29 files with product links and offsets. These are development references. The public demos include different hands, mallets, microphones, rooms, processing and sometimes overlapping notes. The individual [RAV player](https://ravvast.com/collections/rav-vast) assets are useful tonal targets. Their recording and editing chain is unknown. The [Iowa xylophone](https://theremin.music.uiowa.edu/MISxylophone.html) and [vibraphone](https://theremin.music.uiowa.edu/MISvibraphone.html) sequences provide separate mallets and dynamics.

Run this at the fixture commit `9ae9ebefb` and again on the current tree using different new output directories. Supply local audio matching the manifest. The script needs FFmpeg, NumPy and SciPy. Its header explains how to extract audio from the product videos.

```sh
DRUM_RENDER_DIR=/tmp/drum-after cargo test --release --locked -p clip-workbench --lib render_percussion_comparisons -- --ignored
python scripts/compare_percussion.py /path/to/references /tmp/drum-before /tmp/drum-after
python scripts/compare_percussion.py --friction /path/to/references /tmp/drum-after
```

The harness strikes each fresh, dry voice at 0.72. It uses the first field unless specified, a 0.78 radius for edge strokes and 0.42 for gong comparisons. Wind gongs use a 15 mm crown without a rim or boss. The 40-inch Chau fixture uses a 40 mm crown, 60 mm rim and 140 mm boss. The cowbells use 203 × 99 and 114 × 73 mm. Nominal sizes come from the listings. Profiles, wall gauges and bell widths are estimates. Pitched fixtures use the nearest nominal note and equal temperament at A440.

The comparison decodes mono at 24 kHz and aligns the attack at 10% of the local peak after a 40 Hz high pass for detection only. The first three columns after each identifier show the strongest local spectral peaks in Hz in a Hann window of 115 ms, extended to 320 ms for gongs, steel tongues and bars. The remaining columns are in dB. They measure the first 20 ms above 3.5 kHz relative to the first 100 ms broadband, the high band share in a 100 ms Hann window, the 110–210 ms level relative to 0–50 ms and, for the longer windows, 750–1,000 ms relative to 0–100 ms. Peak rank can swap between adjacent partials. A difference in strongest frequency need not be a tuning error.

| Instrument and measurement | Recorded | Before | Revised |
| --- | ---: | ---: | ---: |
| Wind gongs, 24 and 32 inch, strongest Hz | 83 / 64 | 38 / 21 | 85 / 62 |
| Chau gong, 40 inch, strongest Hz | 149 | 37 | 163 |
| Bongos, high and low peaks across two pairs, Hz | 347–351 / 292–319 | 280 / 176 | 349 / 301 |
| Djembe, center and edge, Hz | 62–67 / 229–288 | 154 / 245 | 64 / 245 |
| Cabasa, high band share, dB | −0.1 | −3.1 | −0.2 |
| Cajón, low peak, Hz | 75–78 | 106 | 79 |
| Claves, early decay, dB | −26.4 to −25.9 | −30.3 | −25.9 |
| Cowbell, large and small, early decay, dB | −27.5 / −23.4 | −9.9 / −9.6 | −24.0 / −23.6 |
| Wood block, single F5 and set excerpt, Hz | 836 / 1,042 | 1,742 | 872 |
| Handpan D3 / C4, early decay, dB | −2.3 / −3.2 | −3.0 / −2.8 | −2.7 / −2.6 |
| Steel tongues F2 / A2, strongest Hz | 440 / 523 | 87 / 110 | 437 / 550 |
| Wooden tongues D3 / C4, phrase window level change, dB | −2.9 / −4.1 | −5.2 / −5.0 | −3.5 / −3.4 |
| Xylophone F4 / C5, sustain, dB | −25.6 / −40.3 | −72.4 / −76.9 | −25.9 / −38.4 |
| Vibraphone C4, two dynamics, sustain, dB | −2.3 / −3.9 | −31.2 | −4.1 |

Across these 35 windows, median absolute early-decay error fell from 3.9 to 1.2 dB, improving in 30 windows. For the 13 longer examples, median absolute sustain error fell from 6.8 to 1.8 dB. Median absolute strongest-peak error fell from 43 to 3 Hz. That statistic includes instruments explicitly set to the measured note. It is particularly sensitive to which overtones dominate.

A second pass spread the impact on the gong, handpan and wooden tongues over a finite contact time. The 24-inch gong’s attack band went from −21.8 to −39.4 dB against −43.2 dB recorded. Longer, quieter high-frequency scatter on skins and tuned fields then brought the median absolute high-band share error from 24.3 dB originally and 20.2 dB after contact shaping to 8.0 dB. The attack metric improved from 7.1 to 3.1 dB median absolute error. The remaining high-band mismatch is substantial, especially on hard xylophone attacks. A broadband tail cannot capture every high partial.

The main changes are a diameter-dependent in-plane stiffness term alongside bending and crown stiffness in gongs, different head and opening radiation for the goblet and paired skins, lower cabasa shell participation at low frequency, and separate loss and excitation profiles for wood, bells and tuned fields. Short bar sustain came partly from excessive energy transfer into the lossy tube. Both complex poles remain. The steel tongue model uses a low register with strong higher partials and a more octave-dominated upper register. The transition at 156 Hz is an approximation.

The model still misses the full spread of gong partials and some sympathetic notes in the handpan and wooden tongue demos. The larger cowbell has a strong recorded 998 Hz partial alongside 445 Hz. The simulated lower wall mode agrees at 446 Hz but its other wall rings near 1,137 Hz. These measurements cannot establish an exact product match or blind listening preference.

### Listening checks

I listened to the 35 recording and render pairs in shuffled A/B order within each pair, then checked the identities, replayed short attacks and listened to longer phrases. I also compared the previous dry renders, alternative strike positions and four friction windows. This was a qualitative review. The comparison used approximate level matching, dry engine output and mono recordings, with audible room and production differences. The same velocity and contact settings were used for both vibraphone dynamics.

**A limitation of the decay figures.** Several excerpts include another hit within the 110–210 ms window. Both cajón examples have a second attack about 120–130 ms later. The wooden tongue phrases have another note around 160 ms, and the higher bongo examples include a slap around 180 ms. The djembe performances have additional taps behind the principal hits. The table and 35-window summary retain the measured levels, but the affected rows describe phrases. In particular, these cajón examples cannot establish how long a single hit rings.

As a sensitivity check, excluding both bongo pairs’ high strokes, all four djembe excerpts, both cajón excerpts and both wooden tongue excerpts leaves 25 windows. The median absolute early-level error falls from 3.2 to 0.8 dB on this subset, with 21 of 25 improving. This exclusion was chosen after listening. It does not provide independent validation.

| Instrument | What remains audible |
| --- | --- |
| Struck gong | The lower register is more convincing. The simulated struck tone settles into a buzzy, steady pitch very quickly. The real upper tones swell, beat and recede at different times. The three simulated sizes sound more alike than the references. |
| Rubbed gong | The smaller simulated ball can bring out another register. The large ball produces a very even hum on the constant-speed arc. The recording repeatedly catches, releases and swells. Hand motion and contact pressure were uncontrolled in the video. |
| Bongos and djembe | The djembe center has more convincing bass. Both skins need more distinction between the noisy hand contact and the rounded note. High bongo strokes especially sound like short electronic tones. |
| Cajón and cabasa | The cajón edge adds a conspicuous burst of hiss. In the recording the slap and wire response are easier to distinguish. The simulated cabasa has discrete metallic pings where the real beads make a much more continuous scrape. |
| Claves, block and cowbells | The claves sound glassy and the block has a rounded pop instead of the hollow knock in the demos. The large bell is fairly close. The small bell lacks the competing metallic tones behind the attack. |
| Handpan and tongues | The simulated handpan and wooden tongues start too smoothly. The low steel tongues have more of the right overtones now, but those tones arrive together and hold their balance. In the recordings a sharp attack develops into a different, shifting chord. |
| Xylophone and vibraphone | The longer bar sustain is an improvement. The xylophone still lacks the sharp mallet sound. The vibraphone motor produces a very regular pulse. Check with the motor off before attributing the difference to the bar. |

### Friction mallets

[Gongs Unlimited's 6 cm ball comparison](https://www.youtube.com/watch?v=Wvc7uI2HuAs&t=254s) demonstrates a 30-inch wind gong at 254 s and a 20-inch gong at 307 s. The 24-inch [Atlantis](https://www.youtube.com/watch?v=IOjazK31dyM) and 32-inch [Temple](https://www.youtube.com/watch?v=JawavvfFjrE) demos also list their mallets. The [friction instrument overview](https://barthopkin.com/adventures-in-friction/) describes the role of the compliant ball. Our contact law is a reduced velocity-weakening approximation. It projects plate velocity and applies impulses with the same weights. A finite difference across the patch approximates rocking of the stem. Its direction follows the drag. Larger balls suppress shorter wavelengths. The impulse is limited to the momentum required to equalize speeds. A stationary contact therefore cannot add energy. The stem compliance and normal velocity conversion are effective parameters, not measured coefficients.

The dry `Rub20-60.wav` and `Rub30-60.wav` fixtures follow a 0.59-radius arc at 0.88 rad/s with 60 updates per second and 0.72 pressure. Excitation stops at three seconds. Using 450 ms Hann windows and the same peak measurement, the 20-inch reference near 310 and 313 s sustains about 97–100 Hz. The modeled 60 mm pass at 1.5 and 2.5 s peaks at 103 Hz. Around 257 and 264 s the 30-inch example emphasizes 75–76 Hz and includes an intermittent upper voice near 284 Hz. The same modeled pass stays near 64 Hz and misses much of that upper voice. Substituting the 30 mm ball moves the dominant mode to 319 Hz at 1.5 s. That is a sensitivity check. The video does not establish the precise pressure, angle, profile or trajectory.

The first trial sometimes failed to speak within a second and could barely change registers. The revised contact develops an audible sustained response during a moving stroke. The tests exercise passive contact, lift without another pointer event, choking, previous kit defaults, and sample-exact replay of a moving gesture. The friction state belongs to the live gong. It does not play a separate recording.

### Model assumptions

* The gong couples low and high velocities through a rotation that preserves their combined squared magnitude. Its amplitude-dependent pitch and bloom approximate some behavior discussed in [Nonlinearity, chaos, and the sound of shallow gongs](https://phys.unsw.edu.au/music/people/publications/Leggeetal1989.pdf). It does not calculate chaotic transitions or solve the shell geometry.
* The skin modes use circular membrane ratios with separate air and body resonances. The cajón combines flexural panel modes, a port and a thresholded noise response. Claves use free beam estimates. Cowbell wall families, block slit and cabasa shell use reduced geometry estimates. Random bead contacts follow the approach described for [PhISEM cabasa](https://csound.com/manual/opcodes/cabasa/).
* Separate note fields use tuned partials and shared cavity motion, informed by [Hang vibration and radiation measurements](https://acoustics.ippt.pan.pl/index.php/aa/article/download/709/627) and [wooden tongue drum measurements](https://etd.ohiolink.edu/acprod/odb_etd/ws/send_file/send?accession=ohiou1428423607&disposition=inline). The root and scale specify the finished tuning. Material and dimensions affect decay and partial balance. This model cannot derive a fabrication pattern for a particular instrument.
* The bar model interpolates from uniform flexural ratios toward tuned targets, drawing on [Beaton et al. on idiophone bar tuning](https://caml.music.mcgill.ca/lib/exe/fetch.php?media=publications%3Abeaton_idiophonebartuning_jasa_2021.pdf). Each fundamental retains both lossy bar and tube poles. The 48-family bank also retains an upper partial per bar and another for the lowest nine bars. The vibraphone shutter modulates radiated level.
* Each piece uses one equivalent round footprint for room geometry. The same reduced shapes drive local excitation, pressure reception, close microphone projections and the Focus motion display. Noncircular bodies, individual bars and the two bongo heads do not have separate room paths. The hand and mallet controls model the effective hardness of an impact. They do not solve the motion of every finger or bead.

## Cymbals

We used [Paiste's product catalogue](https://www.paiste.com/en/support/s-dealers/product-data) to group edge, bow, bell, stick and pedal examples. Product photos helped distinguish folded edges, finishes and surface treatment. They cannot establish the thickness profile or confirm which individual disc was recorded. Two implausibly labelled splash entries and a duplicate clip were excluded.

The [manifest](../../scripts/drum_cymbals.csv) records 218 development clips and 57 check clips. The split keeps the articulations of each model together. The check set was reserved before this pass. Some catalogue recordings had been explored during earlier development, so this is a check on the revision, not a blind listening study.

Below are medians for three rendered velocities per articulation. The centroid measures the brightness of the 30–220 ms body in Hz. Peak time and the last block above −40 dB are in ms. The last two columns pair the new render with the reserved recordings.

| Strike | Check clips | Earlier centroid | Revised centroid | Recorded centroid | Peak time | Last −40 dB |
|---|---:|---:|---:|---:|---:|---:|
| Crash | 4 | 2303 | 4653 | 5978 | 140 / 85 | 3000 / 3245 |
| China | 6 | 1942 | 5136 | 5493 | 100 / 75 | 1970 / 2495 |
| Splash | 3 | 5018 | 6824 | 9034 | 40 / 50 | 1280 / 1290 |
| Ride bow | 4 | 2228 | 6719 | 6786 | 0 / 0 | 4180 / 5445 |
| Ride bell | 4 | 3347 | 3957 | 4223 | 0 / 0 | 2650 / 4435 |
| Hat pedal | 12 | 5571 | 8497 | 8569 | 0 / 20 | 220 / 200 |
| Hat closed | 12 | 8647 | 9216 | 9751 | 0 / 20 | 280 / 230 |
| Hat open | 12 | 5255 | 5957 | 6520 | 0 / 20 | 3160 / 515 |

The crash now swells as energy moves into dense resonances. The short-lived upper bands of the splash fade faster than the lower wash. The ride's early tip sound is strongest away from the cup. These numbers record the first pass. The follow-up below revisits ride sustain and splash brightness. Open hat clips contain a pedal close. A freely ringing model should ring longer. The [Big Rusty Drums](https://karoryfer-samples.myshopify.com/pages/free-big-rusty-drums) close mic gave 70, 140, 265, 595, 725 and 1290 ms to −20 dB from tight to fully open. The simulation gives 130, 660 and 1330 ms at closed, halfway and open.

### Follow-up on ride and splash

A single decay time hid an important mismatch. The original ride bow was still above −20 dB at 1.42 s yet fell below −40 dB too soon. The 14 development bow recordings had median last crossings at 0.58 and 6.37 s. The revised simulation separates a short stick transient, slowly beating bending modes and stronger damping near the cup. Hammering splits pairs of directional modes. Two frequency limits let a small splash start brighter and lose its upper bands while the lower wash is still audible. These are empirical estimates. The [cymbal metallurgy study](https://www.jstage.jst.go.jp/article/jinstmet/83/4/83_J2018056/_html/-char/en) illustrates why even detailed construction dimensions cannot determine exact damping.

The previous check set was visible during this follow-up, so these medians describe calibration. They do not measure performance on new cymbals.

| Strike | Revised body centroid | Last −20 dB | Last −40 dB | Check clips at −40 dB |
| --- | ---: | ---: | ---: | ---: |
| Ride bow | 6578 Hz | 780 ms | 5440 ms | 5445 ms |
| Ride bell | 4250 Hz | 780 ms | 4920 ms | 4435 ms |
| Splash | 8481 Hz | 590 ms | 1330 ms | 1290 ms |

The bell still holds too much early energy compared with the 420 ms median to −20 dB for the 14 development clips. The strongest splash partial also sits too low even though the broadband brightness is closer. The simulator fades residual motion before a voice goes idle at about nine seconds.

To repeat the comparison, place a copy of the CSV next to the corresponding MP3 files. Each numeric filename before its extension is the file ID at `https://www.paiste.com/file/ID`. The script checks SHA-256 hashes and does no downloading. Use the render command in the [drum guide](drums-dev.md) and install NumPy, SciPy and FFmpeg.

```sh
python3 scripts/compare_drums.py manifest /path/to/drum_cymbals.csv --extended
python3 scripts/compare_drums.py manifest /path/to/drum_cymbals.csv --extended --split test
python3 scripts/compare_drums.py sim "$DRUM_RENDER_DIR" --extended
```

For other sets use columns `model,split,kind,file` with optional `channel` (zero-based WAV channel) and `sha256`. Omit channel to average the channels. Use `train` or `test` for split. Extended output includes two 190 ms windows starting at 250 and 800 ms. Only complete windows above −40 dB contribute. The last column flags the count of files ending within 100 ms of the last block above −40 dB.

## Kick and snare

The kick comparison covered 262 strikes across [Virtuosity](https://versilian-studios.com/virtuosity-drums/), [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit), Big Rusty Drums and [Naked Drums](https://github.com/sfzinstruments/WilkinsonAudio.NakedDrums/tree/407732a548606ac715ad8f3fbac63d9f4df77c0d). Multiple microphones are different views of the same strike. On the last kit, the inside mic's attack power above 1.5 kHz went from −52 to −26 dB over five velocity layers. The model increases the click with velocity, with a larger change for compliant tips. Heavy muffling shortens the ring independently of burying the beater. The weight slider marks the range in [Drum's beater survey](https://drummagazine.com/beat-it-43-bass-drum-beaters-reviewed/).

The snare and tom review covered 1,802 snare files and 1,284 tom files, including [Super Sweet Samples](https://supersweetsamples.com/free-drum-samples) and [MDLib](https://www.mattprockup.com/percussion-dataset). For the latter, see Matthew Prockup, Erik M. Schmidt, Jeffrey J. Scott and Youngmoo E. Kim, “Toward Understanding Expressive Percussion Through Content Based Analysis,” ISMIR 2013, pp. 143–148. That set is for education and research only. Side stick on Virtuosity reached −20/−40 dB at 40/155 ms, Big Rusty at 50/265 ms. Longer hoop resonances moved our 20/60 ms to 60/130 ms. The room and sympathetic response still influence the tail.

## Open frames, kettles and taiko

A fast head can briefly outrun an incoming stick. The solver now tracks the gap until the tip touches again, rebounds or reaches the contact time limit. It uses normal membrane velocity for the microphone signal while the mesh shows displacement. A stationary deflection contributes no moving air.

**Rototom**. [Royotoms](https://www.alanvista.com/plugin.php?slug=royotoms) provides 48 dry hits. The median of six A3 takes reached −20/−40 dB at 475/1040 ms. Our 221 Hz setting moved from 190/390 to 480/1010 ms. The 29 [vintage Remo previews](https://freesound.org/people/vladimirugel/packs/26230/) include an 8-inch two-ply head around 287 Hz. The corresponding simulation gave 270/710 ms against 290/1020 ms on those stick hits. Their later sound is more dominated by the second mode. Air loading, foam and the frame all affect relative modal decay, as discussed by [Marogna and Avanzini](https://avanzini.di.unimi.it/downloads/publications/marogna_dafx09.pdf#page=4). Tension uses the fundamental of the unobstructed head, unlike a tap near a drum lug.

**Timpani**. The [Versilian Community Sample Library](https://github.com/sgossner/VCSL/tree/c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e/Membranophones/Struck%20Membranophones) contributed 234 individual hits from two banks. All 34 configurations of the second bank brightened between layers 2 and 5, and 31 reached −20 dB sooner. Median body centroids ranged from 155 to 352 Hz. At 142 Hz our hard felt now moves from 162 to 375 Hz, with −20 dB times of 670 and 520 ms. The TU Berlin pedal instrument has a wider range of brightness on accents. The nominal note alone does not specify head diameter or damping.

**Taiko**. The 19-inch model starts near 103 Hz with the rear head slightly tighter. See [Suzuki and Miyamoto](https://www.jstage.jst.go.jp/article/ast/33/4/33_E1209/_pdf#page=2) for nagado measurements. Medium, light and two heavy bachi settings change effective mass and contact hardness. Four [hall strikes](https://freesound.org/people/whatsanickname4u/sounds/95624/) gave a 104 Hz body peak and 515/1230 ms decay against the model's 104 Hz and 580/1170 ms. The model's body centroid is still low at 130 versus 185 Hz. The hall and instrument dimensions are uncontrolled, and smaller shime and Noh drums have very different spectra.

## Wire brush

The brush study used [Big Rusty Drums](https://karoryfer-samples.myshopify.com/pages/free-big-rusty-drums) and [Swirly Drums](https://shop.karoryfer.com/pages/free-swirly-drums). On the same 14 × 8 inch snare, the top mic attack centroid rose from 273 Hz for 40 stick hits to 586 Hz for 32 brush hits. The fraction above 1.5 kHz rose from −19 to −11 dB. On the simulated studio snare the corresponding figures are 257 to 683 Hz and −22 to −12 dB. Initial brush energy is spread over 18 ms. The brush tail reached −40 dB at 180 ms, up from 120 ms, versus 240 ms recorded.

On 36 Virtuosity center strikes with wires engaged the median −20 and −40 dB crossings were 50 and 200 ms. With wires released the 12 strikes reached them at 90 and 250 ms. The studio model now gives 70 and 210 ms engaged and 160 and 310 ms released. The longer high-frequency wire response brought the engaged body centroid to 1,294 Hz against 1,244 Hz recorded. The released model is still dark, with just −59 dB of body energy above 1.5 kHz versus −20 dB recorded. These are different instruments and mic positions. Comparing the same kick excitation with and without the snare bed also checks that the extra sustain leaves sympathetic wire noise over 40 dB below the kick.

Five patches approximate the wire fan. Its modal drive depends on the position and velocity of the vibrating patch. Velocity sets normal load during sweeps. The traverse speed sets scrape intensity and stopping releases the brush, letting the surface keep moving. The filtered friction term approximates unresolved tip noise. Individual bent wires and stick-slip contacts are not resolved.

## Local damping experiment

The [distributed loading study](https://www.mdpi.com/2624-599X/5/3/47) and [studio damping experiments](https://www.arpjournal.com/asarpwp/sound-at-source-the-creative-practice-of-re-heading-dampening-and-drum-tuning-for-the-contemporary-metal-genre/) motivated separate controls for position and mass. The simulation couples each pad to the moving head through an estimated spring and dashpot. Force is spread over a small footprint. No matched recordings of a particular gel formulation were used.

For the high tom struck at 27% radius at three velocities, the median dominant 30–220 ms peak and −20/−40 dB decay times were as follows.

| Condition | Hz | −20 dB | −40 dB |
| --- | ---: | ---: | ---: |
| Bare | 132 | 540 ms | 1120 ms |
| 3 g at 83% radius | 127 | 160 ms | 450 ms |
| 3 g at center | 102 | 170 ms | 520 ms |

These are simulated changes. A separate direction test excites two perpendicular modes together. A pad on the stationary diameter of one leaves that component unchanged while braking the other.

## Press strokes

Across 288 MDLib snare buzzes and 24 Virtuosity buzzes we used the wires-off recordings to estimate rebound spacing. The detector used 1 ms energy above 10 kHz, peaks at least 10 ms apart within 27 dB of the strongest, with 8 dB prominence. It found at least three peaks in 142 out of 144 MDLib buzzes and only two of the 96 ordinary controls. The first gaps were 26, 42 and 55 ms for short, medium and long. Secondary acoustic peaks are proxies for tip contacts. Grip forces and coefficients of restitution are unknown.

The stick has a spring and preload at the grip that tighten as the player presses. The same moving membrane drives every collision. [Oss’s free rebound experiment](https://iris.unitn.it/retrieve/8e75e667-bae9-4b03-9889-bb8919eaf733/Oss_2022_Phys._Educ._57_065021.pdf) covers the unforced case. At 29% radius and velocity 0.76 the studio snare gives major force peaks about 25, 42 and 56 ms after first contact. A medium press reaches −20 and −40 dB at 180 and 240 ms versus 215 and 475 ms recorded. Long presses still lack some quiet sustain. The same player does not produce identical bounces on every drum.

## Snare microphone pairs

We compared 340 matched top and bottom captures across [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit), [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) and [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/snare_14). Ordinary center hits were the primary check. For each pair the first 80 ms were bandpassed at 100–350 Hz and 1.5–9 kHz, then correlated over ±1.25 ms. Gains are unknown. The high band includes stick and hoop as well as wires.

On 29 DRSKit and 98 CrocellKit snare strikes the bottom onset lagged by 0.41 and 0.39 ms. Median signed low-band peak correlation was −0.93 and −0.92 before polarity correction. Peak absolute high-band correlation was only 0.10 and 0.13. The original simulation gave 0.98–0.99. Giving the near and screened faces distinct diffuse coil radiation with a shared collision envelope brought this to 0.10, preserving the 0.42 ms delay. The modeled low band remains more strongly coupled than recorded.

At 10–40 ms the ratio of high-band to low-band energy was 11 and 13 dB higher underneath on those kits. The studio model moved from about 5 to 10 dB. Big Rusty's 40 center strikes showed less than 1 dB difference, while 28 edge hits gave about 9 dB. Microphone placement, drum construction and performance all matter.

## Cymbal grabs

We compared 21 stopped crashes and 21 free hits in the centre overhead of [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit). The change in broadband and high-frequency decay put the median grab around 290 ms after onset. That estimate sets the test event time only. A live grab acts immediately. Measure 10 ms RMS blocks relative to the 40 ms before contact.

| Time after grab | Recorded crash loss | Model loss |
| --- | ---: | ---: |
| 50 ms | 5.3 dB | 6.7 dB |
| 100 ms | 11 dB | 11.7 dB |
| 200 ms | 20 dB | 19.2 dB |
| 400 ms | 30.7 dB | 30.2 dB |

The recorded crash fell 20 and 40 dB in 200 and 640 ms. The model took 220 and 620 ms. At 8–16 kHz the 20 dB times were 110 and 120 ms, versus 240 and 200 ms at 1.5–4 kHz. A grip damps the bright wash quickly and leaves low modes ringing. Pressure zero releases the remaining vibration. The [TD-27 MIDI implementation](https://static.roland.com/assets/media/pdf/TD-27_MIDI_Imple_eng04_W.pdf#page=6) describes pad pressure and release.

[Big Rusty Drums](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples) supplied paired close and overhead examples across five cymbals. The 18-inch China fell 20 and 40 dB in 150 and 340 ms against 140 and 400 ms rendered. The 22-inch ride took 350 and 1,650 ms against 320 and 1,080 ms. The quiet ride tail remains short. The rendered splash dropped 20 dB in 70 ms, close to the edited Paiste clips. Differences in mic position, editing and unknown hand pressure limit these comparisons.

## Ring after the initial contact

Measure the energy above 1.5 kHz relative to all frequencies in the same 30–220 ms window. Compare the median of three Studio strike strengths with the medians of comparable direct microphones. The kick is the outer mic. The snare and tom recordings here have the wires off.

| Piece | Recorded | Earlier model | With upper modes |
| --- | ---: | ---: | ---: |
| DRSKit kick, held, 28 hits | −50 dB | −68 dB | −50 dB |
| DRSKit kick, released, 29 hits | −54 dB | −72 dB | −55 dB |
| MDLib 12-inch rack, 96 hits | −43 dB | −72 dB | −44 dB |
| MDLib 16-inch floor, 96 hits | −52 dB | −74 dB | −53 dB |
| MDLib and Virtuosity center snare, 32 and 12 hits | −26 and −20 dB | −59 dB | −27 dB |

On the two snare sets 92–95% of that upper energy fell below 3 kHz. The simulator now excites pairs of short resonances at peak compression. They continue through subsequent impacts while the head model determines the changing force. Turning off the strainer leaves that ring audible. The mesh shows the low modes of the playing surface. It cannot resolve all of this higher-frequency radiation, which may also come from the hoop and shell.

The strongest 50 Hz interval above 1.5 kHz during 30–130 ms accounts for 18% of simulated held kick energy in that band versus about 14% recorded. The rack and floor give 30% and 34% versus 20% and 15%. The toms still sound more pitched in this band. The model also loses the quiet top end above 3 kHz early on the kick. These are relative microphone comparisons across different instruments, tunings, rooms and players.

Position matters as much as the center result. At full velocity, moving from 30% to 70% radius initially increased the high fraction by 8.6 dB during attack and 4.5 dB in the body. Scaling the head path by the local overlap of the fundamental reduced the changes to +1.8 and +0.8 dB. Comparable hard off-center strikes in Virtuosity gave 0 and −3.9 dB, and Big Rusty gave +2.4 and −0.9 dB. The sample sets do not specify identical positions.

## Repeated strikes

The comparison render includes `rideroll` and `crashroll`. Each begins with a single strike, then four intervals of 630 ms and eight of 315 ms. Measure changes within each take and use the median across instruments or simulated velocities. The reference patterns came from 13 rides and five Wild Crashes in the [Paiste audio catalogue](https://www.paiste.com/en/support/s-dealers/product-data). They have no calibrated force or position metadata.

| When the pace doubles | Recorded change | Rendered change |
| --- | ---: | ---: |
| Ride level before impact | +4.5 dB | +5.9 dB |
| Ride attack, strongest 10 ms | −0.8 dB | +0.8 dB |
| Ride attack above the ringing sound | −5.1 dB | −5.2 dB |
| Crash level before impact | +7.6 dB | +7.9 dB |
| Crash peak in the first 50 ms | +3.5 dB | +4.0 dB |
| Crash peak below 1 kHz | +0.2 dB | +0.5 dB |
| Crash peak at 60–270 ms | +3.2 dB | +2.9 dB |

The existing moving plate and wash reproduce most of the change in contrast. The ride body from 60–180 ms still rises about 2 dB more than in the recordings. The recordings cannot distinguish a playing adjustment from an effect of the vibrating surface. We kept the force calculation and added no automatic attenuation for fast rolls.

## Strike dynamics

For the [14-inch Big Rusty hi-hat](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/hihat_14) we measured 70 stick strikes across six pedal positions. The Paiste comparison added 47 paired open and closed examples. Those often include a pedal close, so we used them to assess attack contrast only. The additional render sweep covered 11 openings at 64% radius and three velocities, plus the same openings at 95% radius and medium velocity.

| Measurement | Recording | Model before | Model after |
| --- | ---: | ---: | ---: |
| Closed attack centroid, soft to hard | 3.9–9.9 kHz | 9.14–9.15 kHz | 5.9–8.3 kHz |
| Open attack centroid, soft to hard | 2.4–5.3 kHz | 6.46–6.41 kHz | 2.4–4.7 kHz |
| Open decay to −20 dB above 8 kHz | 380 ms | 1,010 ms | 340 ms |
| Open decay to −40 dB above 1.5 kHz | 4,655 ms | 2,200 ms | 2,920 ms |

The strike excites a short, bright band more strongly at high speed. Its decay depends on separation. The quieter middle register of a free plate rings longer. Median broadband −20 dB times for closed, half and open are now 120, 640 and 1,430 ms. The recorded middle tail is still longer, and recorded velocity layers have no measured tip speeds.

For snare center hits, compare 1.5–9 kHz RMS at 30–90 ms with the first 5 ms. Across a rise of 8 dB in initial 100–350 Hz energy, the ratio fell by 1.0, 2.2, 3.1 and 7.5 dB on Virtuosity, Big Rusty, Crocell and DRSKit respectively. The old model rose 0.2 dB. Allowing the radiation from overlapping coil contacts to saturate gave a 2.1 dB fall. The mechanical reaction and decay rate are unchanged. Subtracting otherwise identical renders with wires on and off keeps sympathetic wire contributions more than 40 dB below direct kick and tom hits in the Studio setup.

## Kick mic pair

The [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) comparison uses 100 simultaneous inside and outside strikes. The other 107 pairs used a pedal-side or sub mic. The Studio comparison puts the inside capsule halfway down the shell, with the outside capsule 6 cm beyond the front head. Use equal gains and no spill or room sound. Compare the median of three strike strengths.

The second channel uses a different projection of the same upper modes and its own diffuse texture driven by the beater envelope. Peak absolute correlation at 1.5–9 kHz over the first 100 ms fell from 0.85 to 0.24 versus 0.26 recorded. The outside onset at 5.5% of each mic's own peak lagged by 1.00 ms versus 0.86 ms recorded. The UI displays geometric delay. The waveform threshold also depends on timbre. The ratio of high to low energy was 2.5 dB lower outside in the first 30 ms and 1.6 dB higher over 30–110 ms. Crocell gave −5.4 and +2.4 dB. Low frequencies still correlate too closely, with a 25–120 Hz peak of 1.00 versus 0.83. The model does not resolve the full pressure field inside the shell.

## Two-head tom pitch

[EXA's tom tuning recordings](https://exaltd.com/sound-files) give both lug frequencies for 34 of the 35 examples on 12, 13, 14 and 16 inch drums. We matched the published taps with Studio heads, assumed depths of 8, 10, 14 and 16 inches, a close mic, no bleed or coupling, radius 0.27 and strengths 0.40, 0.73 and 1.00. Each recording therefore contributes three comparisons. Match the fundamental in the 220–540 ms Hann window, using a quadratic fit to the log power around the peak. Compare the strongest partial within 1.30–1.75 times that frequency when it falls within 25 dB of the fundamental.

Reducing the correction for head mismatch cut median absolute pitch error against the audio from 78.2 to 18.7 cents. Putting the first diametric mode at the batter tap and removing its duplicate auxiliary tone moved the partial ratio from 1.593 to 1.512. The measured median was 1.508 in 25 clear recordings. The pitch target now stays fixed when switching interval profiles within the available tuning range.

All these examples have a higher resonant head and similar intervals. This is calibration on one tuning family. The 16 inch estimates still differ by about 40 cents. Shell depths and strike speeds were unknown. The larger drums also had a greater pitch drop after the attack. Differences in damping between collections were too large to justify changing the depth response alone.

## Splash and China wash by diameter

We measured 21 splash and 21 China catalogue demos, then checked another three splashes and six Chinas held out from the fit. Diameter matching used the closest stock geometry at radius 0.80 and strength 0.73 through the overhead pair. In the 30–220 ms Hann spectrum, compare the strongest 500 Hz interval as well as individual peaks. The wash now uses separate band centers, widths and size dependence for each family. Hits near the cup excite less delayed wash than hits on the edge.

| Median absolute error on held-out demos | Before | After |
| --- | ---: | ---: |
| Splash, loudest 500 Hz band center | 3,347 Hz | 759 Hz |
| Splash, 8–12 kHz power fraction | 4.4 dB | 0.1 dB |
| China, loudest 500 Hz band center | 4,758 Hz | 1,072 Hz |
| China, 4–8 kHz power fraction | 2.1 dB | 0.3 dB |

There are tradeoffs. Splash centroid error rose from 588 to 739 Hz, and the quiet tail remains too bright. The single strongest China partial was less predictable, with error increasing from 2,912 to 3,596 Hz. The measured examples cover edge hits. Cup behavior is a simulation check. There were too few otherwise matched perforated examples to isolate the contribution of holes.

## Bass response at the port

Using the same 100 Crocell pairs, we repeated the pressure comparison at 13 simulated strike strengths from 0.30 to 1.00. The kick now has a damped pressure response driven by the live contact force. Its frequency combines the existing port resonance and the estimated free front-head fundamental in quadrature. The contribution to each mic mixes pressure and velocity differently. It fades out as the opening closes. This is an empirical approximation for pickup at the port. It does not add a membrane eigenmode or change the mechanical motion when moving a microphone.

| Measurement | Earlier Studio | Updated Studio | Crocell |
| --- | ---: | ---: | ---: |
| Peak correlation, 25–120 Hz | 1.00 | 0.82 | 0.83 |
| Inside bass change, 0–50 to 110–240 ms | −9.4 dB | −9.9 dB | −12.7 dB |
| Outside bass change, same windows | −8.9 dB | −15.4 dB | −21.8 dB |

Compare peak correlation over ±3 ms in the first 100 ms. With the revised model the quiet, middle and loud thirds reached 0.80, 0.82 and 0.83 versus 0.78, 0.83 and 0.86 when sorting the recordings by kit power. The high-band absolute correlation was 0.28 versus 0.26 recorded. The reference has a lower bass peak near 38 Hz. Using a 38 Hz tuning and damping of 0.60 gave −13.9 and −20.3 dB decay. Relative phase around 50 and 145 Hz still differs and the 110–180 Hz band dies away too quickly. These recordings represent one instrument and microphone arrangement.

## Cross-stick and rimshot

We screened 334 snare hits and compared 254 labeled center, rimshot and cross-stick recordings with wires on, plus 22 center and cross-stick hits with wires off. We excluded ambiguous rim labels. The sessions were [Virtuosity](https://versilian-studios.com/virtuosity-drums/), [Big Rusty](https://karoryfer-samples.myshopify.com/pages/free-big-rusty-drums) and [Crocell](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit). Strike forces, exact positions and damping were unknown. We compared each articulation to the center of the same instrument through the same mic.

For Studio maple, solo the close mic with no bleed or sympathetic coupling. Use velocities 0.40, 0.73 and 1.00 and take the median at each position. Comparing rimshots with center hits, the share of energy above 1.5 kHz rose by 5.1 dB in the first 30 ms and fell by 5.1 dB from 30 to 220 ms. The old model rose by 15.9 and 3.5 dB respectively. Recorded changes ranged from +4.6 to +6.0 dB for attack and −6.8 to −2.0 dB for sustain.

In a cross-stick the hand damps the batter while the resting end still moves it. The strongest body peak shifted from 1,659 to 1,085 Hz, near 1,087–1,089 Hz in the three recorded cross-stick groups. The simulated tail still falls to −40 dB in 130 ms, sooner than the two wired groups at 155 and 265 ms.

## Hi-hat footwork

The pedal study used 47 Paiste development chicks with 12 reserved, ten [Crocell](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) chicks and all 20 pedal chicks and 16 foot splashes in [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/hihat_14). We measured the loudest 2 ms interval after a fourth-order 1.5 kHz high-pass filter. This peak arrived 20–29 ms into the three recorded groups. The model shifted from 6 to 16 ms. Faster closing speeds now build a brighter, shorter burst as the rim sectors touch.

Opening fully 10 ms after a foot stroke, the simulated level fell 10 dB in 200 ms, down from 350 ms. The recorded median was 180 ms. Above 8 kHz the time to drop 20 dB moved from 440 to 300 ms against 340 ms recorded. The simulated attack is still bright. The recordings do not identify pedal travel or release speed. The 10 ms hold is a test case. A separate 400 ms hold checks that releasing the pedal after contact pressure has dissipated produces very little sound.

## Kick dynamics and pedal technique

The [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit) audience channel has 28 held and 29 released hits. Sort each technique by the library's power metadata, divide into thirds and compare the median time to fall 20 dB. The Studio maple comparison uses the solo close signal with no bleed or coupling, radius 0.10, and velocities 0.25, 0.32, 0.40, 0.48, 0.56, 0.64, 0.73, 0.82, 0.91 and 1.00. The groups rank loudness within each source. Absolute force is unknown.

| Technique | Recorded quiet / medium / loud (ms) | Previous (ms) | Revised (ms) |
|---|---|---|---|
| Bury | 325 / 260 / 180 | 270 / 270 / 270 | 325 / 240 / 180 |
| Rebound | 660 / 410 / 300 | 520 / 520 / 530 | 650 / 460 / 280 |

A separate check used [quartertone's 12 nylon hits](https://freesound.org/people/quartertone/packs/8586/) on an unmuffled 22 × 16 inch kick with a six-inch port. A 44 Hz model with plastic as a proxy, inside mic halfway in and free rebound gave 1,215 / 970 / 700 ms versus 1,250 / 920 / 670 ms recorded. The previews have a looped tail, so we excluded the late decay. The extra loss is an empirical, decaying load. Another strike adds to what remains. Foot pressure acts at the contact patch.

The previous attack ceiling made a loud plastic hit as dark as felt. The revised limit preserves its click. [Surfjira's 19 paired-session examples](https://freesound.org/people/Surfjira/packs/3595/) have a coin on the plastic setup, which prevents isolating material. The nylon recording also combines close and overhead sound. The model still underestimates the increase in broadband brightness with velocity and the late sustain on buried hits.

## Cymbal contact and rebound

The previous point mass returned almost all its speed after a strike. At 5.32 m/s and 78% radius on the stock ride, the wooden 5A returned at 5.22 m/s and the felt mallet at 5.27 m/s. Adding a bending mode and dissipating energy during compression and release reduced these to about 2.0 and 2.2 m/s. The new values are model outputs. We have no measured restitution for these particular sticks and cymbals.

The shaft model uses the first bending frequencies in [Wagner, appendix B](https://www.speech.kth.se/publications/masterprojects/2006/AndreasWagner.pdf) as a guide for wooden sticks. [Woodhouse’s bouncing experiments and simulations](https://euphonics.org/12-1-the-mechanics-of-bouncing/) illustrate how stick vibration changes the force pulse. The felt contact law builds on [Samejima’s model](https://www.jstage.jst.go.jp/article/ast/42/6/42_E2087/_article). Participation, grip damping and tip loss are estimates. The stick has one bending mode and no simulated arm. The calculation checks momentum against integrated force for six implements on five cymbal families.

For an eight-inch splash at two thirds radius we approximated three incoming speeds from [the motion capture plot in figure 3](https://www.mdpi.com/2624-599X/5/1/10). At 1.26, 3.22 and 4.83 m/s our contact lasted 0.333, 0.292 and 0.271 ms, against the paper’s simulated 0.35 and 0.25 ms for the two extremes. One audio sample spans 0.021 ms. This comparison checks duration only. The study used relative force.

With shaft motion alone, ride bow decay to −40 dB shortened from 5,440 to 4,560 ms. Driving the attack and wash with the actual sample-by-sample impulse restored 5,440 ms against the 5,445 ms check median. Crash body centroid moved from 4,653 to 5,397 Hz against 5,978 Hz recorded. Fully open hat body centroid moved from 2,405 to 2,960 Hz against 3,082 Hz for the open Big Rusty close mic. Its −20 dB time shifted from 1,430 to 1,180 ms against 1,300 ms recorded. The ride and hat results vary with the exact spot and microphone.

## Partially open hats

The [Big Rusty 14-inch hat](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/hihat_14) supplied 224 stick hits with separate tip and shank labels. Its tip strikes fell 20 dB in 140, 275, 500, 795 and 1,300 ms for closed, loose, quarter, half and open. The labels describe playing technique, not measured plate distances. A second set of 60 [Virtuosity](https://github.com/sfzinstruments/virtuosity_drums/blob/9f04cf9a734527edfbb0a4eee1f674e45bbf71bc/VirtuosityDrumsManual.pdf) strikes included held and slowly closing hats.

We reduced loss for lightly touching plates and increased the sustained middle register. Across closed, quarter, half and open the simulated tip strikes went from 130/320/660/1,180 to 130/450/720/1,290 ms. On a 90 ms closing ramp the time from −10 to −30 dB remained 80 ms, compared with 70 ms across 47 Paiste abrupt endings. The two-second ramp still dies sooner than the slow-close recordings. Exact pedal trajectories are unavailable.

The same set contains 88 shank strokes. For closed, loose and quarter open, the recorded median peak arrived at 20/35/30 ms and the level fell 20 dB in 240/805/1,215 ms. Just changing stick hardness gave immediate peaks and 110/220/410 ms in the model. Letting the impulse rock the pair and feed a delayed rubbing sound gave 10/30/30 ms and 260/820/1,200 ms at 95% radius and 73% velocity. The simulated quarter-open tail took 1,940 ms to fall 40 dB against 1,820 ms recorded. This is a comparison against a single instrument across velocity layers. Half and fully open shank hits are extrapolations. See [cymbal striking technique](https://drummagazine.com/the-art-of-cymbal-striking/) for the two contact surfaces.

## Kick-induced snare response

The [Virtuosity kit](https://versilian-studios.com/Distro/VirtuosityDrumsManual.pdf#page=9) has parallel wires-on and wires-off takes. For 16 kick hits in each condition compare 4–9 kHz on the snare mic at 30–90 ms to 35–180 Hz at 0–120 ms. At the highest layer, enabling the wires raised this ratio by 24 dB. The simulation previously gave 7 dB.

Air pressure now drives the compressing mode of the two snare heads in proportion to their opposing motion, following the paired mode shapes in [Scott and Morrison, figure 8](https://acousticstoday.org/wp-content/uploads/2022/11/The-Acoustics-of-the-Modern-Jazz-Drum-Kit-E.-K.-Ellington-Scott-and-Andrew-Morrison.pdf#page=7). The transfer coefficient is an empirical estimate. The simulated contrast is now 25 dB, although the wires-on ratio remains about 9 dB below this particular recording. At normal kick strength the change is much smaller in the stereo mix. Separate takes and microphone geometry limit direct comparisons.

## Bass drum pillow

In [Yamaha’s bass drum experiment](https://www.yamaha.com/en/musical_instrument_guide/drums/mechanism/mechanism004.html) we measured three strikes apiece for six treatments. Median time down 20 dB went from 200 ms empty to 120 ms with cotton or cushioning. Relative to the initial 50 ms, energy in the 25–120 Hz band at 175–265 ms dropped by about 10 dB with either filling. The clips are low bitrate and strike velocity is unknown. In [Big Rusty Drums](https://karoryfer-samples.myshopify.com/pages/free-big-rusty-drums), 24 undamped and 56 damped kicks also show much shorter sustain on the close mic. The latter recordings do not establish the material or placement.

The simulation applies velocity-dependent resistance independently to the two heads, weighted by the mean squared mode shape across a lower patch and by motion on each face. In the 22-inch Studio kick trial with a held beater, the median 20 dB times at six strengths were 245 ms without a pillow, 165 ms on either head alone and 135 ms on both at 25% contact. With both heads touched, the late low band dropped by about 13 dB relative to the empty case. These settings approximate the contrast between setups. They do not specify a known filling mass or a measured contact force.

## Beater face and contact noise

We measured the first 30 ms of the kick in two bands, 8–13 kHz relative to 3–8 kHz. The Studio felt beater produced −6.4 dB. [Surfjira’s felt recording](https://freesound.org/people/Surfjira/packs/3595/) gave −16.0 dB. Other recordings also showed less top end, including Crocell inside and outside at −15.6 and −14.9 dB. Filtering the diffuse impact separately at the two mics brought the Studio felt median to −16.1 dB. The same ten velocities kept the held and released 20 dB decay times at 255 and 490 ms.

[Kim’s comparison of twelve beaters](https://www.dbpia.co.kr/journal/detail?nodeId=T14042022) informed the material ordering. The plastic tip emphasizes the upper click more than rubber or wood. Stiffness still determines the force pulse. The separate high-frequency gains for wood and hard rubber are estimates. The public plastic recording includes a coin. A second [nylon series](https://freesound.org/people/quartertone/packs/8586/) mixes in overheads. Our loudest plastic strikes still lack some of that series’ upper-midrange energy.

## Ride bell, bow and edge

We compared three strike zones on 18 [Paiste rides](https://www.paiste.com/en/support/s-dealers/product-data). The main comparison used 14 models. We kept four separate for a second comparison, though their summaries were visible during tuning. The demo files have unknown mic settings. A representative set covers the [bell](https://www.paiste.com/file/3174), [bow](https://www.paiste.com/file/3176) and [edge](https://www.paiste.com/file/3175).

All 14 rides had a darker attack and later peak on the edge than on the bow. The outer plate now excites a pair of bending resonances and a slow wash, with losses that respond to damping, grip and perforation. The split pair stands in for a group of partials. Its 425 Hz centre for a 21-inch ride and 14 Hz separation are fitted approximations. Each new contact drives the existing state.

| Edge measurement | Earlier model | Revised model | 14 recorded rides |
| --- | ---: | ---: | ---: |
| Initial strongest partial | 1,019 Hz | 425 Hz | 423 Hz |
| Initial spectral centroid | 6,846 Hz | 1,906 Hz | 1,887 Hz |
| Time of peak | 0 ms | 20 ms | 15 ms |
| Centroid at 800 ms | 1,128 Hz | 3,190 Hz | 3,192 Hz |
| Time to fall 20 dB above 8 kHz | 300 ms | 1,320 ms | 1,340 ms |

The isolated simulations used 20–22 inch rides at strengths 0.40, 0.73 and 1. The edge still runs bright over 30–440 ms and rings longer than the main comparison. The other four recordings reached their peaks in 10 ms and fell 20 dB above 8 kHz in 1,195 ms. The [Big Rusty 22-inch ride](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/ride_22) has a particularly dark edge. These settings fit a ringing ride more closely.

## Stereo overheads

We compared 743 stereo pairs across [Virtuosity](https://versilian-studios.com/Distro/VirtuosityDrumsManual.pdf#page=3), [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit) and [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit). Perspective and placement vary, so we compared changes within each kit. The ride bow attack favoured one side more than its wash. In the 1.2–11 kHz band the side difference averaged over 0–15 ms and 15–100 ms went from 7.0 to 2.0 dB on DRSKit and 5.9 to 1.8 dB on Virtuosity. Bell hits stayed much steadier.

The model steers the brief bow contact toward the nearer overhead with distance-dependent gain. The median simulated side difference went from 3.5 / 3.2 dB to 7.3 / 3.6 dB at 59% radius. The attack energy summed over both channels changed by −0.11 dB. Mirroring the kit reverses the effect. A coincident pair cancels it. The recorded channels remain less correlated than the simulation after accounting for arrival time.

## Concert kettles and open frames

The later timpani model lets the central mode compress the kettle air while the selected pitch sets the first diametric mode. The centre estimate uses effective depth and an estimated entrained mass. The preferred partials spread slightly as depth decreases, bounded at half the reference depth. Compare [Christian et al.](https://doi.org/10.1121/1.391449) and [Fletcher and Rossing, tables 18.2–4](https://csclub.uwaterloo.ca/~pbarfuss/The_Physics_of_Musical_Instruments.pdf#page=514). With the principal at 145 Hz, a 26 × 15 inch kettle gives a 128 Hz central mode. At 142 Hz and 66% radius our three hard felt renders gave a median body peak of 142 Hz and a 590 ms fall to −20 dB. At dead centre the rapid loss of the symmetric modes removes a spurious lingering high note with hard mallets.

We reserved ten VCSL configurations (60 hits) from the new partial fitting. Their broadband measurements had already been seen. Comparing four upper peaks relative to the principal at 220–620 ms, mean absolute error fell from 18.4 to 5.3 dB. The fifth overtook the principal by 3.3 dB, compared with 2.9 dB recorded. The median per-configuration error in time to −20 dB grew from 73 to 130 ms. Real diameters and mallets are uncertain.

Rototoms now include frequency-dependent air loading relative to the selected fundamental, following [Marogna and Avanzini, equations 13–14](https://avanzini.di.unimi.it/downloads/publications/marogna_dafx09.pdf#page=4). A heavy head sustains the first diametric mode longer. Its two lobes move in opposition so centre support damping largely cancels, except with a practice mute. Against the 6, 8 and 10 inch vintage recordings above, the median absolute error in this mode’s decay time fell from 0.98 to 0.37 seconds. The 8-inch two-ply simulation reached −20/−40 dB at 280/800 ms against 290/1020 recorded. The late balance of the two lowest modes is less accurate on the other two open frames. On the 8-inch example a muted frame struck at 68% radius gives a 21.8 dB second-mode advantage at 700 ms against 19.6 dB recorded. We chose these settings by comparing spectra. The recording does not document the support or strike point.

## Nagado skin and bachi

The two heads use independent surface densities. The starting value of 4 kg/m² comes from the approximate 2 mm thickness and 2,000 kg/m³ density in [Suzuki et al.](https://www.jstage.jst.go.jp/article/ast/30/5/30_5_348/_pdf#page=1). The lighter two choices use the end points in [Ono et al.](https://www.jstage.jst.go.jp/article/ast/30/6/30_6_410/_pdf/-char/en#page=6). The 3 and 5 kg/m² choices bracket the starting weight for experiments. The impact loss, upper partial radiation and stick texture are estimates. An earlier attempt to add upper harmonics without adjusting moving mass caused a false octave at 133 Hz.

With a medium bachi at 35% radius, the default body centroid moved from 130 to 167 Hz against [185 Hz in the hall recording](https://freesound.org/people/whatsanickname4u/sounds/95624/). The peak moved from 104 to 103 Hz, against 104 recorded. Times to −20 and −40 dB moved from 580/1170 to 590/1200 ms against 515/1230 ms. The first part of the decay remains slow.

For a separate check we set the pitch to 133 Hz using four spaced [MUSASHI strokes by Kyoko Murakami](https://tokoton634.com/archives/846). Their median body centroid was 161 Hz. The simulation went from 220 to 194 Hz. On two more sequences of 16 eighth notes each, replicating strike times at three strengths brought simulated centroids from 219/222 to 197/194 Hz. The recordings were darker at 149/141 Hz. Those hits overlap and share a performer and recording setup.

### Phase across the pair

After compensating for relative delay, the simulated overheads used to carry almost identical signals. We now approximate different paths across the radiating surface with two short allpass chains. The delay sums match at low frequencies. The amount depends on the projected radius seen from the two microphone positions and goes to zero at coincidence. See [Schlecht, section 4](https://acris.aalto.fi/ws/portalfiles/portal/39746762/Frequency_Dependent_Schroeder_Allpass_Filters.pdf#page=9) for the underlying approach. The specific delay lengths and feedback are listening-model parameters, not measured reflection paths.

At 1.2–11 kHz, 15–100 ms after the strike, we searched ±5 ms for the strongest normalized correlation. The median over three ride bow strikes fell from 0.99 to 0.37 against 0.15–0.21 recorded. The bell stayed more coherent at 0.70 against 0.26–0.51 recorded. The measured arrival difference remained 1.35 ms and the bow level difference measured 7.4 dB at onset and 3.6 dB later. Folding the overheads to mono changed energy by −0.37 to +0.05 dB across nine ride renders. Including the other microphones changed the mono mix by −1.16 to +0.26 dB.

On snare and toms only the upper detail passes through this stage. The pitched component stays aligned with the close mics. In the same band the three toms still have correlations of 0.55–0.79 against about 0.22 in DRSKit. Kick and concert percussion keep the original paths.

## Wire radiation at the underside capsule

We compared 29 centre strikes from [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit), 98 from [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) and 40 from [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/snare_14). Start the two channels together at the earlier 5.5% onset. Use forward and reverse third-order Butterworth bandpasses. On each mic compare mean-square energy at 4–9 kHz with 1.5–4 kHz. At 10–40 ms the median underside ratios were +1.80, +2.02 and +2.06 dB respectively. Different capsule responses and positions remain in that comparison.

Across 96 strikes varying radius, strength, angle and initial noise state, a damped coil resonance around 5.5 kHz moved this ratio from −3.42 to +2.04 dB. At 40–100 ms it moved from −3.42 to +2.31 dB against +1.95 to +2.44 dB recorded. Another 32 centre hits gave +2.18 dB. Edge hits at +2.08 were brighter than Big Rusty's +0.32. The change affects the underside texture after contact. The top signal and wires-off output were unchanged. The kick-induced snare change stayed within 0.02 dB at 4–9 kHz. Low-frequency polarity agreement still varies much more across the recordings than across simulated strikes.

## Kick radiation at the overheads

[Hanna Pavill's directivity measurements](https://physics.byu.edu/docs/thesis/1793#page=25) motivate the low-frequency axial response. The model estimates how the response broadens with frequency using the radius and the speed of sound. It assumes the kick faces along the room depth. At higher frequencies the two capsules hear different blends of the attack and the far head. The transition, weights and phase filters are engineering estimates for a kit drum.

For the attack, measure peak absolute correlation over ±5 ms between the overheads in the 1.2–11 kHz band. Use 0–15 ms and 15–100 ms from the earlier onset. Across 100 Crocell, 57 DRS, 80 Big Rusty and 32 [Virtuosity](https://versilian-studios.com/Distro/VirtuosityDrumsManual.pdf#page=9) strikes the median pairs were 0.28 / 0.15, 0.36 / 0.18, 0.45 / 0.14 and 0.36 / 0.23. Big Rusty and Virtuosity were reserved for checking this change. The model went from 1.00 / 1.00 to 0.43 / 0.33.

At 0–30 ms, compare the same high band against 25–120 Hz in each signal, then subtract the inside mic ratio from the overhead ratio. The estimate went from −1.93 to +6.78 dB against Crocell's +8.44 dB. At 30–110 ms it still reaches only +7.52 against +26.21 dB. The low end remains strongly correlated. The default mono kick dropped 1.15 dB. At 120 cm the first arrival was 3.27 ms after the inside mic or 0 ms with alignment. The low-frequency peak moved by about 1.4 ms. Aligning the first arrival cannot align every frequency.

## Repeated stick contact

Compare hits in the same velocity layer within 3 dB RMS over 0–220 ms. For the unlayered Crocell crashes use the level criterion alone. Compute median absolute differences between pairs of spectral centroids. With up to 5 mm of contact spread and a small variation of tip incidence on solid sticks, the 22-inch ride bow attack difference at 0–30 ms rose from 250 to 556 Hz. [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc/Samples/ride_22) and [Virtuosity](https://github.com/sfzinstruments/virtuosity_drums/tree/9f04cf9a734527edfbb0a4eee1f674e45bbf71bc/Samples/oh) gave 489 and 693 Hz. The 17-inch crash difference at 30–220 ms rose from 83 to 323 Hz against 358 and 541 Hz on the two Crocell crashes. At separate 21 and 18 inch settings the model reached 499 and 495 Hz. The played velocity, nominal pad coordinate and strike time stay fixed. The incidence and effective radius are estimates. The original recordings lack individual force and position measurements.

For ongoing strokes compare four intervals at 630 ms and eight at 315 ms with the 13 rides and five Wild Crashes from the repeated strike study. Median within-section level differences were 0.68 / 0.77 dB for the rides and 1.28 / 0.84 dB for crashes. The model changed from 0.21 / 0.28 to 0.64 / 0.69 dB on rides and 0.43 / 0.32 to 0.77 / 0.52 dB on crashes. Fast crashes still vary too little. Isolated ride body colour varies too much.

## Sympathetic toms

We compared 112 tom, 157 kick and 118 snare strikes from [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit) and [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit). Find each receiving tom's pitch from quiet direct hits. Measure its close mic within 5 Hz either side of that pitch from 110 to 390 ms, relative to the striking mic's mean square over the first 80 ms. Use the louder two thirds of each source group and take the median of pair medians. In a separate check normalized by each mic's 75th percentile direct attack, the unstruck rack's 101 Hz peak stood 19 dB above the striking rack's mic in Crocell. The analogous 77 Hz peak in DRS stood 15 dB above the source floor tom.

| Source | DRS | Crocell | Previous model | Revised model |
| --- | ---: | ---: | ---: | ---: |
| Kick | −39 dB | −41 dB | −89 dB | −47 dB |
| Snare | −53 dB | −60 dB | −79 dB | −55 dB |
| Another tom | −50 dB | −43 dB | −82 dB | −51 dB |

The model uses pre-mic radiation with spill disabled for the comparison. A delayed pressure difference excites the receiving head's first two modes, with a 120 ms taper keyed only to direct hits. Taper and gains are estimates. The recordings include [spill and sympathetic vibration](https://dafx12.york.ac.uk/papers/dafx12_submission_5.pdf#page=2) and cannot isolate transmission through shared stands. Closely matched kick and tom can overreact. Tom-to-tom upper partials still run about 14 dB low.

## Snare shell colour

A [comparison of fourteen shell materials](https://www.riss.kr/link?id=T12816388) held heads, tuning, edge and hardware setup, playing force and recording conditions consistent. It supports stronger metal mids and highs, steel leaning toward mids and brass toward highs. We changed the contribution of six upper structural resonances. Brass exceeded steel in the 1.5–4 kHz top-mic band in 25 of 30 paired renders, up from 10. The stereo difference remained small at +0.02 dB. The study supplies directions only. The gains are estimates. Shell thickness alone would miss the [influence of edge reinforcement](https://doi.org/10.3390/ma12244069).

## Crash cutouts

An [18-inch solid](https://sabian.com/product/11806xeb-18-inch-hhx-evolution-crash/) and [cutout](https://sabian.com/product/11800xeb-18-inch-hhx-evolution-o-zone-crash/) pair, plus three thin B20 Meinl pairs (Vintage 16, Traditional 18 and Brilliant 18), informed a faster bright wash and less low-frequency projection. The late ring can persist. The four drilled attack centroids at 0–30 ms had a mean absolute error of 618 Hz, down from 2,178 Hz. Compare close captures with coupling and bleed disabled at 82% radius, median of 40%, 73% and full velocity. Solid crash and splash controls were unchanged across 36 renders.

Recording gain, strike, exact weight and geometry vary. Slots and mixed hole sizes have only approximate counterparts. Error in the drilled-minus-solid change in 8 kHz high-pass decay to −20 dB grew from 160 to 273 ms. The held-out [Vintage 18](https://meinlcymbals.com/en/products/b18vc-m3958.html) and [Vintage Trash](https://meinlcymbals.com/en/products/b18trc-m3954.html) attacks rose from 2,065 to 4,264 Hz against 1,486 to 3,501 Hz simulated. Both recorded early decay times lengthened, a direction the model missed. [Placement affects individual modes differently](https://doi.org/10.1121/1.3588691).

Measurements of 40 holes across six Sabian photos put the ring near 72% of the radius. Six openings at 13.2% radius or eight at 11.7% remove roughly 10–11% of the disc. Smaller splashes vary more. For the denser pattern, photos from the [L80 series](https://zildjian.com/products/l80-low-volume-16-crash) suggest 23–28% open area and thousands of graduated holes. The view uses 346 larger holes at 26.4% open area. These proportions include uncertainty from curvature and camera angle.

## Practice cymbals

A [three-set comparison](https://www.drumsundpercussion.de/tests/wie-leise-gehts-drei-low-volume-beckensaetze-im-vergleich-mit-video/) measured maximum differences of 18.5 to 25 dB from conventional cymbals. Weighting and stroke force are uncertain. A pressure factor of 0.077 and weaker low projection on single plates gave reductions of 20–22.5 dB in the simulated 10 ms peaks of nine articulations. This is a relative listening control and cannot predict room SPL.

Measure the last distinct hit in the official [10-inch splash](https://zildjian.com/products/l80-low-volume-10-splash), [16-inch crash](https://zildjian.com/products/l80-low-volume-16-crash), [18-inch China](https://zildjian.com/products/l80-low-volume-18-china) and [20-inch ride](https://zildjian.com/products/l80-low-volume-20-ride) demos. Repeating three edge or five bell strokes at those spacings brought mean absolute errors at −20 and −40 dB from 553 and 1,705 ms to 103 and 560 ms. The 20-inch ride bell still fades too quickly. Gain in the individual clips is unknown. Hi-hats share the pressure estimate without a matched decay measurement.

## Strainer and strand count

[Seven same-drum strainer comparisons](https://www.sweetwater.com/insync/do-snare-wires-really-change-your-sound/) include four loud and four soft hits each. In the 10–100 ms window compare 4–9 kHz with 100–350 Hz. Brass minus steel on 20 strands was −0.2 and +0.9 dB. The 14 × 6.5 steel model with lug taps of 275 and 360 Hz changed from −8.8 and −10.2 dB to about −0.6 dB for both. The adjusted transverse speed is an effective value for a coil. The strainer setting in the recordings is unknown. The mild extension of high-frequency decay above 20 strands also reflects construction differences in the 30 and 42 strand comparisons.

## Follow-up on quiet toms

The first pass above let the kick feed an almost identically tuned floor tom too strongly. Concentrating the kick pulse near the strike changed the unison response from −23.3 to −31.5 dB and the median 12–24 Hz away by just −0.4 dB. Retuned toward DRS and Crocell, the tom-to-tom upper band moved from −53 and −52 dB to −47 and −46 dB after reducing the dipole loss at small amplitudes. The observed bands were −42 and −41 dB. The studio model's snare-to-tom upper response now runs high at −42 dB against −46 and −52 dB.

## Drilled plate pairs

A ring of N equally spaced bores can split a cosine/sine pair when N divides twice its angular order. [Vinayak and Singh, Table 6](https://doi.org/10.1006/jsvi.1996.0216) report about 1.02% separation for the eight-hole plate's fourth order. Our free annulus calculation yielded 0.97% and averaged 0.52 percentage points absolute error over seven split pairs. [Noga's measurements](https://doi.org/10.1007/s11223-016-9794-8) show strong radial dependence.

For the simulated hole positions we used a flat uniform plate with a clamped hub of radius 0.05 R, free rim and hole edges, and Poisson ratio 0.33. A Rayleigh–Ritz calculation used 32 radial Legendre terms with the clamped boundary factor, angular orders through 144 and integration excluding each bore. The low branch of the six-hole pattern gave signed gaps of −3.58% and +2.21% for orders 3 and 6. Eight holes gave −1.94% for order 4. The two rings share fourfold symmetry and yield weaker splits. Only the lowest radial branch uses these estimates. Dense practice perforations lack a comparable calculation.

On six Sabian O-Zone demos the average attack centroid error changed by only 1 Hz and decay errors were essentially unchanged. Matching peak pairs were no more common than with shifted frequency gaps. This estimates how strike angle affects beating. The recordings cannot validate individual modes of curved bronze plates.

## Kick pickup in neighbouring microphones

Compare 4–9 kHz energy at 0–10 and 30–90 ms to 35–180 Hz at 0–120 ms in each channel. Subtract the left overhead ratio on the same strike. We checked 57 DRSKit and 100 CrocellKit kicks. The studio model now applies the overhead's axial low-frequency attenuation and impact weight to kick spill. The mean absolute discrepancies over rack, floor, hat and ride microphones fell from 5.9/8.6 to 2.4/6.6 dB at onset, and from 12.8/18.2 to 4.6/9.6 dB later. The ride attack still overshoots. Across five default kits and four strengths with wires on and off, median stereo level changed by −0.3 dB and the high band by at most 0.1 dB. Muting bleed preserved the test outputs exactly.

The softest Virtuosity wires-off snare spill was just 0.7 dB above the late noise floor in the high band. Exclude that layer when judging wire response. Separate hits cannot isolate the wire contribution by subtraction.

## Ring after the attack

Run `scripts/compare_drums.py sim "$DRUM_RENDER_DIR" --extended` with Python 3. For each close strike, measure the strongest 25 Hz slice of each band in a Hann window 90–200 ms after onset. Compare both its share of band power and its level relative to the full 0–20 ms attack. Medians below use three Studio strengths. The DRSKit and CrocellKit columns use the inside kick, snare top and individual tom channels. The 380 strikes comprise 157 kicks, 127 snares and 96 toms. The two kits differ in sizes, positions, recording chains and player.

| 700–1500 Hz share | Before | After | DRSKit | CrocellKit |
|---|---:|---:|---:|---:|
| Kick | 52% | 27% | 24% | 20% |
| Snare | 31% | 26% | 20% | 25% |
| High tom | 92% | 40% | 40% | 28% |
| Mid tom | 87% | 40% | 30% | 25% |
| Floor tom | 45% | 30% | 29% | 32% |

The high and mid tom whistles followed the calculated axial air mode. Limiting its Q to 150 above 900 Hz and relaxing the limit inversely with frequency preserved the Studio floor tom. A lower cap removed too much of the deeper note in the EXA comparison. The limit is empirical. Shell groups distribute their original squared weights across neighbouring pairs with unchanged decay, keeping more energy in the middle of each low snare group. A uniform treble decay adjustment lost late energy in several comparisons. The five close renders retained their main peak frequencies and last −20 dB crossing at 10 ms resolution. The high tom's strongest 1.5–4 kHz slice remains about 11–16 dB above those recorded relative to the attack. These measurements cannot establish a listening preference.

A separate check over 112 tom strikes compared the 35–250 Hz balance relative to 1–4 kHz between close and overhead mics. The overheads had 11.8 and 15.0 dB less relative bass in the recordings. The first four simulated kits had 3.1 dB more. Rolling off distant tom motion below the radius-dependent radiation corner gave 7.9 dB less. This changes phase as well as level. The stock high tom's overhead used to cancel about 6.9 dB of close bass and now cancels about 0.1 dB. Some mixed toms consequently get louder. The model retains the flight time, attack and sympathetic excitation.

## Tap tuner and pitch glide

For whole double-headed toms the tuner listens to the settled 300–550 ms interval as well as the 12.5–262.5 ms interval. It falls back to the early reading if the later interval is stronger, has less than 5% of the early power or lacks a clear peak. This adds about 288 ms to the reading. [Nonlinear effects in drum membranes](https://www.research.ed.ac.uk/files/16389380/Nonlinear_Effects_in_Drum_Membranes.pdf#page=5) supports the pitch glide. The time windows and power thresholds are empirical.

We passed 35 [EXA tom recordings](https://exaltd.com/sound-files) through the capture gate with 250 ms of silence beforehand. Mean absolute error against published center pitches fell from 1.30 to 0.75 Hz on the left and 1.23 to 0.77 Hz on the right. Within 2 Hz, counts rose from 25 to 34 and 26 to 32 respectively. These are two views of the same 35 strikes. At 48 kHz the left results held. Error against quiet-strike proxies on 48 DRSKit and 64 CrocellKit hits fell from 4.95 to 1.22 Hz and 7.08 to 2.38 Hz respectively. Those proxies lack calibrated labels.

These results cover free center strikes only. [Richardson and Toulson](https://www.arpjournal.com/asarpwp/fine-tuning-percussion-%E2%80%93-a-new-educational-approach/) show that nearby pitches can coexist on uneven heads. No comparable labelled set of muted single-lug taps was available, so the lug mode keeps its earlier window.

## Listening in context

Compare the Rock, Britpop and Grunge drum stems from [MDB Drums](https://github.com/CarlSouthall/MDBDrums) with Studio maple using their annotated strike times. Use the backbeat strengths and playing positions first. Then vary strike strength, angle and radius and try the snare backbeats as rimshots. Match excerpt RMS for listening. The stems are mono. Fold down the simulated pair for the comparison. No reference audio or annotations ship with the tool.

Rock makes it easy to hear how kick and snare trade places and the short open hat cuts across the backbeat. Listen for the individual strokes in the Britpop snare fill and for the floor tom against the kick near the end of Grunge. The model sounded bass-heavy and the closed hats had a wooden tick. Varying the playing position and approximately matching broad spectral balance still left a pitched snare hit and a separate layer of fizz. The annotations omit force, mic positions and processing. These judgments motivate separate checks against close recordings.

## Bursts of snare wire contact

The 36 interior wire points can land and release at different times. Keep the net force for the reaction on the head. Accumulate the squared positive changes in local load before combining them, so one point landing as another lifts can excite the short wire sound. Mix that response with the slower diffuse texture. The two gains are empirical. The spring forces, string motion and mechanical damping are unchanged.

Using the three paired sets from *Wire radiation at the underside capsule*, measure fluctuations in the 4–10.5 kHz envelope. Align the channels together at the earlier 5.5% onset, bandpass with a third-order Butterworth, smooth power with a Gaussian of 0.38 ms standard deviation and convert to dB. Subtract a 5 ms Gaussian trend. Compare the standard deviation between 5 and 55 ms. Take the median across strokes.

| Set | Hits | Top mic | Under mic |
| --- | ---: | ---: | ---: |
| Big Rusty center | 40 | 3.3 dB | 4.3 dB |
| DRSKit | 29 | 2.3 dB | 3.3 dB |
| CrocellKit | 98 | 2.9 dB | 3.6 dB |
| Studio before | 48 | 1.2 dB | 2.0 dB |
| Studio with local impacts | 48 | 2.3 dB | 4.0 dB |

The simulation used six radii from 0.12 to 0.43, eight strengths from 0.45 to 0.961 and a changing azimuth. Median time of the underside envelope maximum in the first 60 ms moved from 41.6 to 27.8 ms, against 18.4–31.7 ms recorded. Top mic high-band level relative to 100–450 Hz changed by just 0.1 dB. The top mic still has less total envelope variation across this window than any of the recorded kits. Contact alone does not account for the difference.

## Hearing the stick, the head and the plate together

The rolling snare in Britpop was missing the middle of the impact. On the Studio kit its 350–850 Hz response remained weak with the wires released. Three short split resonances now follow the reaction force throughout contact. Their effective frequencies vary with shell dimensions, material and head pitch. Their velocities add to the upper groups excited at peak force. The recordings constrain the combined response but cannot tell us which part belongs to the hoop or stick.

Measure the first 35 ms from 5.5% of peak with third-order causal Butterworth filters. Report the median ratio of 350–850 Hz power to the sum of 40–120 and 120–350 Hz power in dB. Use the direct capsule, 12 Studio strikes per drum, the same 127 recorded snares and 96 toms as in *Ring after the attack*.

| Piece | Before | After | DRSKit | CrocellKit |
| --- | ---: | ---: | ---: | ---: |
| Snare | −16.1 | −8.0 | −7.7 | −11.6 |
| High tom | −24.9 | −14.9 | −12.6 | −19.3 |
| Mid tom | −28.2 | −16.7 | −15.3 | −14.8 |
| Floor tom | −27.7 | −15.4 | −15.2 | −14.4 |

With the wires off the snare changed from −17.8 to −10.4 dB. The 12 Virtuosity strikes measured −8.3 dB. The mid tom remains relatively weak. These band ratios can hide different fundamentals.

The pedal kick lost too much upper bass at some microphone positions. For each higher concentric mode with radial root z, add its signed area average 2 J₁(z) / z to the spatial pickup. Give that broad field the fundamental's directivity. This is an approximation to the pressure radiated by the moving head. The two coupled lowest modes already include the fundamental and angular modes integrate to zero.

For 319 kick captures across CrocellKit, DRSKit, Virtuosity, Big Rusty and [Naked Drums](https://github.com/sfzinstruments/WilkinsonAudio.NakedDrums), keep the loudest two thirds of each group. Compare 105–180 and 180–350 Hz at 0–30 and 30–100 ms relative to 30–105 Hz at 0–30 ms. Align at 5% peak and use fourth-order zero-phase Butterworth filters. For the 50 Naked Drums inside hits reserved for this comparison, mean absolute error over those four median levels fell from 10.5 to 3.1 dB. CrocellKit inside fell from 12.0 to 3.7 dB. The DRSKit held beater still differed by 18.3 dB. Damped Big Rusty went from 8.4 to 8.7 dB with the stock Studio kick. The amount of internal muffling was unknown.

For hi-hats, separate the initial tip impulse from two high bending bands on each plate. The bottom weight changes the separation within each pair. Closing the plates broadens the peaks. After a 3.8 kHz high pass, compare RMS in the first millisecond to 4–15 ms. The closed and open Studio medians changed from +1.4 and +0.4 dB to +10.7 and +8.6 dB. Big Rusty close hits measured +7.1 and +6.3 dB and Virtuosity overheads +16.7 and +13.4 dB. The 48 and 28 recorded strokes differ in both perspective and technique. Studio used a tip at 58% radius and strengths of 0.36, 0.59, 0.76 and 1.0.

## Alternating hands and overhead snare sound

Compare the first 35 ms of pairs matched within 1.5 dB, using maximum waveform correlation over ±2 ms separately at 350–850 and 850–2200 Hz. At a nominal 190 Hz the centre strokes originally gave 0.99 and 0.92. The DRSKit, CrocellKit, Big Rusty and Virtuosity centre samples gave 0.90–0.96 and 0.48–0.64. The model now gives 0.90 and 0.70 across four angles, or 0.90 and 0.59 for alternating hands at ±0.23 radians, 34% radius and 0.76 strength. The comparable rimshot figures across angles changed from 1.00 and 0.99 to 0.87 and 0.61.

Only the new impulse rotates in each pair. A transverse travel estimate based on the batter's first dipole pitch sets the phase. Using the full travel for the contact groups made adjacent strokes too different, so these use 45%. Stronger contact also excites a somewhat brighter response. For a 190 Hz snare the initial low peak rose 11.7 Hz between strengths 0.19 and 0.79. Reducing the effective stretch gives 3.9 Hz. The loudest vs softest thirds differed by −2.9 to +2.0 Hz across DRSKit, CrocellKit and Virtuosity with and without wires. The model retains [amplitude-dependent tension](https://www.research.ed.ac.uk/files/14078222/BILBAO_S_Time_domain_simulation_and_sound_synthesis_for_the_snare_drum.pdf#page=4). The amount is empirical.

Each overhead now receives an estimate of sound travelling from the wire bed around the nearest rim, in addition to the top impact. The delay depends on depth, diameter and stand position. Below the radiation corner, off-axis motion cancels more strongly. This approximates the frequency dependence seen in [open snare measurements](https://physics.byu.edu/docs/thesis/1793). It does not resolve the shell's full diffraction pattern.

For the following check, use 0–60 ms from 5% of each channel's peak. Compare 850–2100 Hz and 2100–12000 Hz power relative to 100–320 Hz, then subtract the close ratio from the overhead ratio. Use the first overhead or Crocell centre and the louder half of strikes by top mic energy. Positive values mean the overhead has more of that band relative to the low note. Both Studio measurements include the alternating-hand changes.

| Median difference, dB | Strokes | 850–2100 Hz | 2100–12000 Hz |
| --- | ---: | ---: | ---: |
| DRSKit | 15 | 2.3 | 2.1 |
| CrocellKit | 49 | 3.9 | 5.6 |
| Big Rusty | 20 | 2.8 | 9.0 |
| Virtuosity | 18 | 4.0 | 1.2 |
| Virtuosity without wires | 6 | 2.7 | 1.3 |
| Studio before | 12 | −3.8 | −3.6 |
| Studio after | 12 | 1.3 | 2.2 |

Studio still understates the first band. The wide spread in the second makes a single larger treble boost difficult to justify. The raw and close channels are independent of this overhead change.

## Floor tom dynamics

The earlier model reproduced a plausible bass tail on several dry drums but barely changed character between light and heavy strokes. Higher concentric modes now radiate through the same area average used for kick. Both members of the coupled fundamental pair radiate according to their normal velocities. The attack gains follow the strike strength, leaving the existing ring alone. On double-headed toms, stronger strain raises the effective tension and adds a little loss while the head is moving furthest.

Compare the early 0–70 ms pitch to 220–540 ms in cents. At 27% radius, strengths 0.26 and 1 gave glides of 4 and 54 cents on the Studio floor tom. The new estimates are 15 and 181 cents. The relative 1–4.4 kHz change grew from 1.1 to 9.6 dB. DRSKit and CrocellKit floors had 16–57 cents of glide on light hits, 255–345 on the strongest. The [MDLib](https://www.mattprockup.com/percussion-dataset) centre strokes gave 49 and 244 cents. See Prockup, Schmidt, Scott and Kim, *Toward Understanding Expressive Percussion Through Content Based Analysis*, ISMIR 2013. Real stroke energy and the simulated strength scale have no absolute calibration.

For consecutive hits use 110–210 ms for the later pitch. Three [Tama 16×14 passages](https://www.bonedo.de/artikel/tama-superstar-classic-schlagzeug-test/) and two [Sonor 14×12 passages](https://www.bonedo.de/artikel/sonor-player-special-edition-sse-13-player-4pc-test/) gave median drops of 31, 65, 75, 121 and 162 cents. Before, the corresponding renders gave 9, 12, 11, 14 and 19. Now they give 36, 42, 43, 75 and 77. These are inferred floor tom runs in mixed reviews. The stroke pattern and pitches are approximate. Across 34 EXA tunings tested at three strengths the settled error rose from 18.7 to 20.0 cents. Comparing the attack to the published pitch gave 35.6 to 75.1 cents. Hard strikes can overshoot the pitch on those examples, which lack force labels.

## Continuous ride strokes

Compare the first six taps of [24 rides played by Nick D’Virgilio](https://www.sweetwater.com/insync/ride-cymbal-shootout-with-sound-samples/). The same wood tips and overheads let us compare the initial contact and low ringing sound across diameters. The low band already responded to edge hits. Exciting the existing bending modes from the bow and more weakly from the cup made the Studio bow's 20 dB decay grow from 780 to 1670 ms in a first trial. Increasing loss in that band brought it back to 780 ms. Two short groups of higher partials colour the stick sound. The model estimates group centres from size and thickness.

For repeated taps the 260–672 Hz share rose from −14.6 to −8.2 dB against −6.4 dB on 18 rides and −4.3 dB on six more used to check the initial design. The final revision used feedback from both sets. For 188 matched bow events in FreeJazz, LatinJazz and ModalJazz, the Studio mix rose from −14.2 to −9.3 dB against −9.3 dB recorded. The spectral centroid still averaged higher, about 5.2 vs 3.5 kHz. Seven FreeJazz bell hits showed the opposite problem, with more low ring than recorded. Bell position, previous notes and model choice matter. Perforated practice rides skip the extra low coupling.

## Kit balance and microphone spill

Use the [ENST-Drums archive](https://zenodo.org/records/7432188) and [recording notes](https://archives.ismir.net/ismir2006/paper/000027.pdf) alongside DRSKit and CrocellKit. Measure the first 120 ms of isolated kick, snare, second rack and first floor tom hits on all four close mics. For each pair, compare the unwanted mic level with the intended one, then swap drums and average the two dB differences. That cancels fixed preamp offsets. It still includes resonant neighbours, placement, clipping and the room. Use the median of the three strongest ENST hits by overhead level, the upper two thirds by close level in the two libraries and Studio strengths 0.54, 0.72 and 0.90. The simulated snare includes its bottom mic. Measure upstream of strip processing.

| Median separation over six pairs | Broadband | Above 1.6 kHz |
| --- | ---: | ---: |
| ENST drummer 1 | 17.4 | 10.2 |
| DRSKit | 18.0 | 15.0 |
| CrocellKit | 19.2 | 11.8 |
| Previous Studio | 37.2 | 36.8 |
| Revised Studio | 19.5 | 15.6 |
| ENST drummer 2, checked afterwards | 18.4 | 14.6 |

The close mic now receives a floor reflection as well as the direct sound. Each arrival has its own delay and capsule angle. The effective source radius, damping and off-axis weights are estimates. Studio bleed starts at 0.80. With just the previous bleed control at maximum the broadband median was 17.4 dB, but two nearby pairs were only 9–10 dB apart. The revised model still has more kick in the mid tom and less snare in the toms than ENST. No recorded impulse or sample from these sets ships with the model.

The extra coherent bass across many mics obscured the backbeat in level-matched playback. We compared flat strips, low cuts alone and low cuts with fader changes on Rock, Britpop, Grunge, FunkJazz, LatinJazz, SpeedMetal, Disco and ModalJazz from [MDB Drums](https://github.com/CarlSouthall/MDBDrums). Relative to the recorded kit stems, the median absolute difference in the 320–850 Hz share was 5.3 dB before, 6.3 with revised bleed alone, 5.0 with cuts and 2.6 with the factory balance. The 850–2100 Hz range still fell short by 6.9 dB. Median peak-to-RMS error grew from 2.0 to 2.9 dB. These are listening aids for rough performance reconstructions. They do not establish the original mixer settings.

## Foot pressure, snare colour and crash articulation

Compare the held and released kick from [MDLib 2.2](https://www.mattprockup.com/percussion-dataset) (Prockup, Schmidt, Scott and Kim, *Toward Understanding Expressive Percussion Through Content Based Analysis*, ISMIR 2013). For the deep kick, the median 30–105 Hz peak in a Hann window from 110 to 210 ms was 64 Hz held and 56 Hz released across 60 strikes each. The old Studio kick returned 55 Hz for both. Supporting the head elastically at the beater patch as long as the pedal is held gave 59 and 55 Hz across 16 strengths. Zero pressure and released renders were unchanged. The support starts at the current displacement on each landing. Other parts of the head keep moving.

A separate timing check used ENST drummer 1, tracks 108 and 109. Keep kicks with a gap over 250 ms before and 120 ms after, excluding nearby snares and toms within 85 ms and clipped hits. For 64 and 85 events, the 90th to 10th percentile spread of the first 110 ms on the kick mic was 12.9 and 17.3 dB. With strengths around 0.76 and only small variations it was 0.84 and 0.75 dB. Driving the model with 0.9 times the 27–112 Hz RMS divided by the track's 96th percentile brought it to 11.0 and 15.3 dB. That comparison uses the recording to estimate playing dynamics. It cannot validate the pedal force curve independently.

On the snare, compare 480–850 Hz at 35–75 ms with broadband energy at 0–35 ms. Letting the upper two impact bands radiate more and fade more slowly brought Studio from −28.1 to −22.1 dB, within the −26.6 to −21.1 dB range of four dry kits. ENST still has a longer and more connected tail at −16.3 dB. An extra pitched layer made the sweep around 580 Hz conspicuous and overshot the dry kits. The opening accents of track 109 sounded closer using rimshots, though the annotation doesn't establish rim contact.

For a solid crash, compare a firm edge stroke followed by a series of lighter taps on the bow. The long wash used to mask almost all the taps. The bow now excites a short stick attack and a ringing band, with less energy transferred into the diffuse wash. On ENST drummer 1 track 131, replay the 94 crash timings near 59% radius, with up to 4.5 percentage points of variation. Compare the loudest 3 ms in the first 40 ms with the 50–130 ms body and the 48–12 ms before each strike, all at 0.8–17 kHz on the overheads.

| Crash contrast in dB | Previous | Revised | Recording |
| --- | ---: | ---: | ---: |
| Attack above body | 0.3 | 10.5 | 12.1 |
| Attack above preceding sound | 1.1 | 15.8 | 15.6 |
| 4–15 kHz change from body to 147–207 ms | −0.1 | −4.1 | −4.8 |

Also check repeated bow and edge hits against the [Paiste recordings](https://www.paiste.com/en/support/s-dealers/product-data) and [Bonedo heavy crash review](https://www.bonedo.de/artikel/sabian-aax-heavy-crashes-18-19-20-test/). For isolated bow strokes the first 20 dB of decay went from 1460 to 720 ms against 740 ms on ENST track 010. The late tail is still short, with 40 dB of decay in 2270 ms against 3410 ms. Some widely spaced attacks still stand out too much on track 108. The lowest ring sounds steadier than the real plates.

## The moving hi-hat rim

Listen to ENST drummer 2 tracks 005–007 and drummer 3 tracks 007–010. Track 010 in particular has a strong single note with much less rubbing than 009. Both drummers use the same event label for several degrees of opening. For drummer 1's disco track 037, a shoulder stroke around one third open sounded closer than a tip at three quarters. The annotation cannot recover the player's technique.

The old contact calculation tested each angular component against its counterpart. The new one samples a location on the same tilted rim used by the pedal, projects the first three bending families onto it and returns the collision impulse through those same shapes. The unresolved vibration of the struck plate contributes to flex and local relative speed. Only a closing, overlapping patch transmits a collision. Without that excitation the impulse preserves joint momentum and dissipates energy. The effective gap, roughness and loss are empirical. See [Physical modeling and sound synthesis of the hi-hat](https://www.jstage.jst.go.jp/article/ast/44/5/44_E2293/_article) for a much more detailed two-shell treatment.

To measure movement in the ring, take the first second after 9% of peak, use 10 ms Hann windows every 2.5 ms and sum 300–1500 Hz power in dB. Subtract Gaussian smooths with standard deviations of 5 and 27.5 ms. Take the standard deviation of the difference starting at 20 ms, while the 6.5–16 kHz band is within 26 dB of its peak. On fully open tip strikes the median was 0.39 dB before and 0.93 dB after, against 1.03 dB on drummer 2 and 1.36 dB on drummer 3 wide open. Studio used 67% radius and strengths 0.28, 0.43, 0.58, 0.73 and 0.88.

For a quarter-open shoulder strike at 89% radius, measure the strongest absolute normalized autocorrelation at lags of 1.875–10 ms after filtering to 300–4100 Hz. From 120 to 230 ms this rose from 0.09 to 0.37 against 0.49 on Big Rusty. The revised model still has less variation between strokes and a particularly clear ringing note at full travel. An initial trial also lost the quiet midrange tail too quickly. At 58% radius and the four strengths in the tip attack check, the 1.5–4.5 kHz band now drops 40 dB in 3.59 s against 1.56 s in that trial. First-millisecond treble contrast is 8.0 dB closed and 11.6 dB wide open.

## Brushes, tom fills and effect cymbals

Compare ENST snare sweeps from drummer 1 track 012 and drummer 2 track 014 with taps by the same player. Use the loudest 10 ms RMS in each stroke. Sweeps were 20.9 and 23.6 dB below taps on the top mic. At 0.65 m/s the Studio gap grew from 6.1 to 20.1 dB. The model now routes the coherent part of a tap into the structural modes. The fan keeps vibrating briefly after the last wire lands. Measured tap energy above 1.5 kHz at 15–30 ms relative to the first 15 ms went from −14.5 to −3.9 dB against −6.1 and −2.9 dB. Sweeps at constant speed still sound steadier than a human gesture. For a more realistic swell, vary drag speed and pressure.

Use isolated toms from all three ENST players, plus 16 layers per tom across DRSKit and CrocellKit (112 strikes). In the 5–10 kHz band, half the energy from −3 to +60 ms arrived by 1.9 ms in both sets of stick hits. The simulation took 5.3 ms. A shorter tip transient feeding a quiet diffuse ring brought that to 1.9 ms. At 120–180 ms the same band relative to the first 75 ms around the fundamental went from −93.0 to −66.6 dB against −64.0 and −65.6 dB. The 1.5–4 kHz body at 8–23 ms remains about 6 dB weak. Rods flex easily but their individual tips still click. For five ENST toms the initial 5–10 kHz level relative to the fundamental was 2.9 dB higher for rods than for sticks. Studio changed from 4.3 dB lower to 2.8 dB higher.

In 205 ENST runs of at least three strokes on the same tom, gaps 44–260 ms, keep 511 follow-ups clear of other hits by 40 ms. The median increase around the fundamental was 4.06 dB both recorded and simulated. These replays estimate strength from each recording's first 42 ms. The upper partials repeated too exactly. Compare magnitude spectra by cosine similarity in 500–1350 Hz on adjacent hits with a clear 23–63 ms window. Over 298 stick pairs, adding position-dependent phase to the new impulse moved the median from 0.879 to 0.810 against 0.807 recorded. The trial alternated left and right by 0.4 radians with up to 0.14 radians of variation. Results depend on the assumed hand positions. The pitched tail still sounds smoother than the recordings.

For solid China and splash cymbals compare the [Meinl review](https://www.bonedo.de/artikel/meinl-soundcaster-fusion-becken-test/) and [Sabian effect packs](https://www.bonedo.de/artikel/sabian-paragon-und-hhx-effect-packs/) with ENST drummer 2 track 010 and drummer 3 track 019. The China can carry a rhythm or swell into a crash. Measure peak 1 ms power in the first 5 ms relative to mean 27–104 ms power in 4–15 kHz. For 41 China taps the recorded median was +13.1 dB. A simulated tap at 55% radius moved from −0.4 to +12.0 dB. For 22 splash taps the equivalent numbers were +12.0 dB recorded, −4.3 to +12.7 dB at 52% radius simulated. Actual radii and force are unknown. On seven additional China and five splash recordings the strongest late frequency was closer, but the early China centroid error rose from 0.81 to 1.04 kHz.

## Quiet taps in a playing kit

Compare 1.6–10 kHz power at 15–30 ms with broadband power at 0–30 ms. On [ENST](https://zenodo.org/records/7432188), exclude other labels within 50 ms and nearby snares within 75 ms before or 60 ms after. Subtract the 40–10 ms pre-hit power and screen the dry mixes for a 4 dB rise in both bands. Group by level within each performance, 18–28 dB below the 90th percentile for light taps and −3 to +6 dB for accents. Spill and the small light-hit groups still limit precision.

| Mono dry mix | Light | Accent | Number in each group |
|---|---:|---:|---:|
| ENST 1 | −12.0 dB | −16.9 dB | 9 / 36 |
| ENST 2 | −10.9 dB | −15.2 dB | 25 / 61 |
| Studio maple before | −15.2 dB | −16.5 dB | 5 / 5 |
| Studio maple revised | −11.0 dB | −16.1 dB | 5 / 5 |

The simulation uses strengths 0.08 and 0.76 at radii 0.16, 0.26, 0.34, 0.41 and 0.48. Individual coil impacts are more audible before other coils build up. The contact forces are unchanged. On the close channel alone the light strokes remain 3–4 dB below the ENST examples. The underside mic's 4–10.5 kHz envelope already fluctuates more than in three paired reference kits on very soft strokes. The DRS isolated hits also vary in the opposite direction. A further blanket increase seems poorly justified.

Ghost pocket and Jazz swing are original two-bar playing tests. Both use the regular hit and pedal paths. The timings, velocities, angles and positions repeat for comparing changes on the same performance. For context, measuring the first 42 ms at 300–1500 Hz on ENST snare channels across selected stick performances gave 10th-to-90th percentile spreads of about 18, 26 and 30 dB across the three players after normalizing within tracks. These are approximate playing contrasts, affected by bleed. In Ghost pocket the six light strikes span about 16–25 dB below the accents on the Studio close channel. A useful listening test is to compare the soft pair in bar two, then check how much remains audible under the hats after turning the tempo up.

## Hi-hat pedal, air pulse and release

A closing edge now excites the same high bending bands as the stick on a separate axis, with a shorter, heavier air pulse. The free rebound of both rims no longer drives sustained bending on the top alone. The engine also checks contact pressure when deciding whether a GM 44 note duplicates a CC4 closure. The 38% threshold relative to incoming speed is a MIDI heuristic. Tests cover a full press, a partial press and a tiny correction 4 ms before a strong note.

On the Studio direct pair, use six speeds from 0.38 to 0.96. Align to the first 1 ms block over 1% of peak high-band power (1.8–15 kHz). Compare the spectral power above 45 Hz to the same 12 [Paiste](https://www.paiste.com/en/support/s-dealers/product-data) check clips used in earlier work. At 0–20 ms, 110–400 Hz went from −10.0 to −6.2 dB, matching the check median. At 0–85 ms, 1.5–4 kHz changed from −6.9 to −11.9 dB against −14.1 recorded. Over the full 85 ms the low-band mean absolute error rose from 5.6 to 6.8 dB. These are comparisons across designs with unknown playing forces and microphone chains.

Release fully after 10 ms. At 160–340 ms the simulated foot splash shifted from a near-single bell tone at a spectral centroid of 0.9 kHz to a shimmer around 5.6 kHz. Compare 5.7 and 4.2 kHz for ENST drummer 1 and [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums). The bright tail still fades sooner than Big Rusty's. For a wide-open stick stroke, ENST drummer 3 track 010 has a darker tail than track 009, but far less of a pure tone than the previous simulation. Reducing long-wave drive separately for the shoulder and tip while retaining short waves moved the tip centroid from 1.3 to 3.1 kHz (recorded 2.6) and time to fall 20 dB from 1,030 to 890 ms (recorded 940). This still understates the pronounced first 110 ms of the recorded attack.

## Tom impact in rolls

The floor tom had a pitched pop in place of the first few milliseconds of a stick hit. We compared isolated close tracks from [ENST](https://perso.telecom-paristech.fr/grichard/ENST-drums/), [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit) and [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit), then checked the direction against 59 hits on four Tama toms in [MuldjordKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:muldjordkit). The last kit has particularly bright attacks. Recorder gain, playing position and compression are uncertain.

The stick force now drives a short pressure response near the first concentric overtone, with a smaller contribution from the scattering of the same tip motion into overlapping higher modes. The first response scales with head area and follows the batter tap pitch. The balance between scattered and coherent motion is fitted, including limits on extrapolation to very high and low tensions. The free head modes keep their own decay.

* On the matched tom probes, the first 6 ms relative to 20–80 ms moved from −1.3 to +2.8 dB. The medians were +3.3 dB for ENST and +3.4 dB for DRSKit and CrocellKit together.
* For middle and lower toms, compare geometric to arithmetic mean spectral power in 650–1,250 Hz over 35–105 ms, Hann window, 1 Hz grid. The simulated median rose from −11.6 to −5.0 dB. ENST measured −4.0 dB. The model still sounds hollow on some fast, high rack runs.
* Across 720 full-strength strikes covering six implements, eight radii, three angles and five tunings, 53 strikes crossed unity on the isolated close signal at the reference gain of 0.28, up from 21. The highest peak decreased from +2.27 to +2.02 dB relative to unity. Standard sticks stayed below unity. These are internal peaks before master limiting. Allow headroom when comparing implements.

## Kick beater separation and chatter

A heavy tip could still be pushing at the stick solver's 10 ms deadline. Let the existing contact calculation determine separation, with a 60 ms guard. On Studio at radius 0.14 and strength 0.76, the elastic felt face then made four more contacts after the initial compression. Its force oscillated sharply. The lossy face makes one more contact, with peak force falling from 125 to 58 N. These are predictions. The test also checks the integrated impulse against the change in beater momentum.

[Dynamic impact experiments on wool felt](https://www.acs.psu.edu/drussell/publications/pianohammer.pdf) motivate different loading and unloading behaviour. We reuse the solver's Hunt–Crossley loss with an estimated coefficient that decreases with hardness. No material coefficients were measured on these beaters. A separate change spreads the kick's two lower structural groups apart and reduces their sustain. Trials with additional impact resonances produced an audible hollow note and were discarded.

Compare [wood](https://www.bonedo.de/artikel/danmar-208-jr-robinson-wood-beater-test/), [felt and plastic](https://www.bonedo.de/artikel/gibraltar-sc-lbdb-bass-drum-beater-test/) and [wool](https://www.bonedo.de/artikel/danmar-209-blk-wool-bassdrum-beater-test/) in the same Bonedo review series. Use the first hit of each of four groups on the damped, ported 22-inch drum. For the model use a 22 × 14 inch kick, 46 Hz target, 5 inch port, damping 0.58, inside mic at 55% depth, radius 0.14 and strengths 0.52 through 0.88 in increments of 0.06. The mic geometry, tuning, damping and strike force are approximations. Compare the mono kit mix after extending the contact window with the subsequent loss and structural changes.

| Median | Elastic | Revised | Recorded |
|---|---:|---:|---:|
| Wood, peak time within first 50 ms | 18.4 ms | 9.4 ms | 11.0 ms |
| Felt, peak time within first 50 ms | 18.0 ms | 9.9 ms | 10.6 ms |
| Wood, 850–2,100 Hz relative to 30–135 Hz, first 115 ms | −12.9 dB | −21.0 dB | −23.8 dB |
| Felt, same bands | −20.0 dB | −24.2 dB | −24.8 dB |

There is still a discrepancy on the 20-inch unported example. The reference felt hit builds to its peak at 29 ms, compared with only 12 ms in the model. The Studio beater-side signal remains leaner in the lower mids than the corresponding DRSKit channel. A single correction would affect different mic positions and resonant heads differently.

### Solid crash attack and shimmer

Compare the first strike of the size-specific [Sabian AAX Heavy](https://www.bonedo.de/artikel/sabian-aax-heavy-crashes-18-19-20-test/), [XS20](https://www.bonedo.de/artikel/sabian-xs20-performance-plus-set/) and [Zildjian Avedis](https://www.bonedo.de/artikel/zildjian-avedis-professional-pro/) examples, excluding figures and combined sizes. Also compare 16–20 inch Paiste crash edge files excluding Swiss, ten for development and four reserved. The Studio overhead pair uses 16, 18 and 20 inches at 0.94 mm, hammer 0.35, strength 0.76 and radii 0.83 and 0.92. Product recordings vary in mic position, processing and strike strength.

| Median | Previous | Revised | Bonedo | Paiste | Reserved |
|---|---:|---:|---:|---:|---:|
| 80–1,500 Hz power, 8–18 ms relative to 90–160 ms, dB | 0.2 | 8.5 | 7.9 | 10.2 | 13.0 |
| Variation between adjacent sixth-octave bands, dB | 8.5 | 4.1 | 4.9 | 4.5 | 3.7 |
| Fine spectral variation in the wash, dB | 2.0 | 3.6 | 4.3 | 3.6 | 3.8 |

For the second row take the standard deviation of successive level differences from 2.52 to 11.31 kHz. Use mono power spectra averaged over 40–450 ms, 80 ms Hann windows at 10 ms spacing. For the third, average over 50–550 ms, take 2.6–8.4 kHz in dB, subtract a Gaussian smooth with 75 Hz standard deviation and report the residual standard deviation.

The old sound had conspicuous separated bands with little detail within them. A short low-frequency pulse now leads a broader wash. Four dispersive return paths scatter energy between unresolved bands, with shorter paths in time at higher frequencies. This is a reduced model of the texture, with an effective bronze stiffness and fitted path lengths. It lacks the local thickness map of an individual cymbal. The reserved strikes still lose more low energy early and have brighter tails. Position, alloy and playing technique remain confounded.

### Snare first contact and closed hat

At the top snare mic, compare mean square in the first millisecond after crossing 5.5% of peak with the next two milliseconds. Median loud center hits measured −2.9 dB for Virtuosity, −2.2 for Big Rusty, −7.4 for Crocell and −2.1 for DRS. The [Sound On Sound SM57 examples](https://www.soundonsound.com/techniques/kick-snare-media) ranged from −5.9 to −4.0 across distances and angles. Seven [wire sets on the same drum](https://www.sweetwater.com/insync/do-snare-wires-really-change-your-sound/) gave −5.2 to −3.3. Multiple mics on the same performance aren't independent observations.

Two short pressure components were reinforcing too strongly at contact. Changing their relative polarity brought Studio accents from +6.6 to −2.0 dB and quieter strokes from +5.1 to −2.2. The strongest peak moves from 4 to 7 ms. The full-mix level of a 0.08 stroke relative to 0.76 changes by only 0.2 dB. This fits the interference in the recorded pressure. Actual mechanical phase and the mic transfer function cannot be recovered separately from these recordings.

For closed hats in MDB Britpop, compare 3,260–3,800 Hz with the mean of 2,500–3,060 and 3,900–4,400 Hz. Average channel powers from five 10 ms Hann frames starting 10 ms after local treble onset. A narrow tick sat 5.4 dB above its neighbours versus −1.7 dB recorded. Letting touching rims constrain this cluster and scatter some of the tip motion into diffuse rattle gives −0.2 dB. The 10.6–15.5 kHz share of 300–15,500 Hz rises from −7.3 to −5.0 dB versus −4.1 recorded. The overall hat is still quieter in this mix. Gospel provides a secondary check with overlapping kick or snare on every stroke. The extra rattle falls away as the plates separate.

### What reaches the room

Use the upper half of the snare strokes by overhead level in [CrocellKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:crocellkit) and [DRSKit](https://www.drumgizmo.org/wiki/doku.php?id=kits:drskit). Compare AmbLeft/Right or AmbL/R, independent of the spot mix. For Studio, take the three loudest overhead captures at radius 0.27 and strengths 0.44, 0.57, 0.67, 0.76, 0.88 and 0.96. Keep the room and overhead sends at unity and measure the stereo pairs before the mixer.

| Room mic median | Crocell (49) | DRS (15) | Previous | Revised |
|---|---:|---:|---:|---:|
| 2.5–6.5 kHz relative to broadband, first 300 ms | −9 dB | −17 dB | −27 dB | −14 dB |
| 30–110 ms relative to first 30 ms | −1 dB | −3 dB | −11 dB | −3 dB |
| 110–210 ms relative to first 30 ms | −12 dB | −15 dB | −21 dB | −8 dB |
| Left/right similarity, first 30 ms | 0.22 | 0.23 | 0.83 | 0.17 |

Align each pair on the first crossing of 5.5% of its peak. Similarity is the maximum absolute normalized cross-correlation up to about 1.1 ms either way after a 350 Hz–12 kHz bandpass. The simulated room remains lively at 110–210 ms. On the kick, the 320–900 Hz body remains weak. These two particular rooms do not cover the range of real spaces.

The adjustable room projects long head motion along the drum axis and includes the underside, with different weights on floor and ceiling paths. Compare the directivity measurements in [Pavill, chapter 2](https://physics.byu.edu/docs/thesis/1793). The concert bass drum and open snare there inform the geometry only. Gains are estimates from listening and level comparisons. Four staggered allpasses per receiver spread the first reflections and the late return. See [Schlecht and Habets on feedback networks and reflection density](https://acris.aalto.fi/ws/portalfiles/portal/44331990/ScatteringFDN.pdf). Recorded room responses retain their own reflections and fixed source geometry. The spot mic's local wire weighting stays out of both the overhead and room sends.

### Filling the gaps between shell resonances

For snare hits compare 320–1,600 Hz in the Hann-windowed 28–112 ms signal. Take 10 log10 of arithmetic over geometric mean power across bins, subtracting a common 2.5 dB periodogram noise allowance. Measure at 48 kHz with zero padding to 48,000 samples for consistent bin spacing. The short window still limits frequency resolution. Higher values indicate more pronounced narrow peaks and gaps.

The shell-facing wire texture previously used a high-frequency residual with little energy in this region. Letting the shell set a lower corner from the head radius fills out the midrange while keeping wire noise out of the bass. Studio accents came down from 8.3 to 4.3 dB at the top mic and from 7.0 to 3.8 overhead. The corresponding top values were 3.7 for Crocell and 3.9 for DRS. The separate Sound On Sound top views ranged from 4.4 to 6.6 and the louder Sweetwater wire set examples from 2.1 to 3.7. The top now sounds darker on some strokes. Contact pulses and bottom coil motion keep their original excitation.

For ride timekeeping, compare the initial 3.7–14.5 kHz tap against 5–18 ms on the bow. The tip's brief impulse can stand out without exciting the two higher circular modes on every stroke. Across 54 selected ride events from ENST drummers 2 (074 and 130) and 3 (090 and 121), the first millisecond was 7.6 dB above the later segment. The matching isolated ride simulation moved from 4.7 to 8.1 dB. Other instruments in the recorded overheads affect this ratio. Keep a separate ear on the wash between strokes. The recurring note is less dominant, but fine high-frequency texture still changes faster than in product recordings.

### Overheads in isolation

Solo the overhead bus and listen to the first accent, gap and second strike. The pair used to hear a very short kick and a sharp snare with nearly identical early ringing on the two sides. More underside wire radiation around the rim and a short, high-passed diffuse field give the snare more sound between the stick and the tail. The close microphones and raw simulation are unchanged in this comparison. The diffuse field approximates an environment above the drums. It does not trace individual ceiling reflections.

Filter each overhead pair to 2–9.5 kHz and align at 5% of peak. Measure the last time the stereo mean power is within 20 dB of its maximum, using half-millisecond bins and Gaussian smoothing with a 2 ms standard deviation. Also compare the maximum absolute interchannel correlation within ±1.1 ms over 50–150 ms. Use the louder half by overhead energy in the first 300 ms, including three of six Studio strikes.

| Source | Snare duration | Snare correlation | Kick duration | Kick correlation |
|---|---:|---:|---:|---:|
| DRS | 136 ms | 0.10 | 81 ms | 0.15 |
| Crocell | 154 ms | 0.10 | 133 ms | 0.11 |
| Studio before | 103 ms | 0.59 | 42 ms | 0.30 |
| Studio after | 161 ms | 0.15 | 108 ms | 0.11 |

This only addresses part of the difference. In the 320–1,600 Hz band the overhead kick still falls away in 83 ms against 143 and 152 ms, and the first part of the simulated snare is still more alike in the two channels. In the full mix the change is subtle.

### A ride should keep its voice between taps

The initial stick tip was audible but a fresh noise draw dominated much of the sound behind it. Compare repeated bow taps with a 20-inch medium ride and play the same change under the MusicDelta jazz performances. For the solid ride, send part of the contact through four paths across the cymbal. Reuse the crash scattering matrix, with a dispersive return and travel loss appropriate to the ride. The stored waves continue through the next tap. Bell and edge strokes from rest and drilled practice rides retain their previous response.

One useful check is whether narrow peaks in the wash persist. Use 80 ms Hann windows at 32–112 and 112–192 ms, average stereo power, subtract the 180 Hz smoothed log spectrum from the 20 Hz smoothed one and correlate the residuals. In 3.9–8 kHz the median on 31 simulated Jazz strokes from the FreeJazz pattern went from 0.11 to 0.81. Both isolated comparisons (120 Sweetwater strokes and 26 ENST strokes) gave 0.78. The 87 MusicDelta jazz examples only gave 0.44. Other instruments and earlier strokes share the recorded channels. Check the strongest individual time lag too. A version without dispersion had a conspicuous repeated echo.

Hand damping is about 3 dB stronger at 250–270 ms. The first millisecond on the ENST timing test is now 9.0 dB above the later tap against 7.6 recorded. The recorded player also accents the rhythm more than the near-constant FreeJazz ride velocities imply.

### Which snare face leads?

The first sound at the top is the stick. On the paired recordings a small part of the *later* treble is heard at the bottom first. A whole-hit correlation masks this reversal. Align on the first crossing of 5% of the pair peak. Filter each channel to 2.1–9.4 kHz, calculate the signed cross-correlation normalized by both window norms, and average the curves across strikes before finding the strongest negative peak within ±110 samples. Positive delay means the bottom leads. Use the captured polarity, before the mixer's inversion, at 48 kHz.

| Pair | 0–8 ms | 8–40 ms | 40–85 ms |
|---|---:|---:|---:|
| Crocell | −21 | +14 | +29 |
| DRS | −29 | +16 | +16 |
| Big Rusty center | −86 | +73 | +73 |
| Studio before | −20 | −21 | −19 |
| Studio after | −20 | +20 | +20 |

Use 72 Studio strikes across six radii and twelve strengths, varying the seed for each. With the same seed at every fresh launch the same noise sequence repeats and dominates the average. The middle window's peak is weak (about −0.10 after, compared with −0.03 before). The estimate includes the microphone geometry. It cannot determine drum depth from a recording.

The wire pressure now reaches the top via a weak direct path and a dispersed return. Depth controls the first arrival, diameter scales the distribution of later paths, and both face-specific textures remain. On eleven ENST performances, comparing the first 30 seconds with strengths estimated from short close-mic bursts, the 1.2–15 kHz power on soft hits at 40–70 ms moved from −7 to −3 dB relative to the first 20 ms. The recorded median was −3 dB. These are different sets of qualifying hits (140 synthetic, 124 recorded). Recorded channels also include other instruments. The model now leans bright around 3.5–8.5 kHz on those soft hits.

### Stick brightness through a tom crescendo

In the MusicDelta FreeJazz kit stem at 85.5–86 seconds, the first five strokes rise by about 18 dB around 165 Hz. The label-based reconstruction played an almost level roll on a 124 Hz drum. Replaying on the higher rack with a rising strength curve is closer, but the recorded roll has a more pronounced stick attack. Separate timing and pitch mistakes from instrument response before tuning the engine.

For attack calibration, use the close channels of 112 DRS and Crocell tom strikes and 59 MuldjordKit strikes, grouped by the eleven drums. Simulate combinations of four radii and ten strengths per tuning. Align each recording to the first crossing of 4.7% peak. Compare each band's mean power in the first 7 ms with 42–380 Hz over 65 ms. Take the median within 6 dB of that drum's strongest bass note, then the median across tunings.

| Close microphone | 3–7.6 kHz | 7.6–14 kHz |
|---|---:|---:|
| Recorded | −14 dB | −29 dB |
| Model before | −19 dB | −21 dB |
| Model after | −15 dB | −27 dB |

The contact spectrum now depends on tip hardness and speed. Actual pressure contributes to the buildup and rebounds feed the same short resonance. The strongest upper sound takes a few milliseconds to develop. The simulated roll still has less variation between neighboring hits and the recorded kits differ markedly above 8 kHz. The gain and bandwidth are estimates across the microphones and drums, not individual tip measurements.

### What reaches the microphone on a backbeat

Use the first 30 seconds of eleven ENST performances with close, overhead and dry mix tracks. Keep the original onset times. Estimate stroke strength from short bursts over the previous background in each close channel, scaled to that channel's 96th percentile. The stick positions, actual forces and recording chain are unknown.

* Snare. On nine usable tracks with strong, separated strokes, compare signed mean top pressure at 0–1 and 2–3 ms after a 7.5% crossing. 166 of 193 recorded strokes reverse sign. The Studio snare went from 0 to 194 of 194. Model the lowest heads moving together using a translating sphere approximation at the batter face, retaining the mechanical velocities for stick and wire contact. The 150–1,200 Hz power in the first 3 ms relative to 20 ms on medium hits went from −6.2 to −1.9 dB (recorded −2.2). The model still reverses too consistently and the broad peak is late.
* Kick. Over 265 strong events, the recorded overhead balance of 120–320 Hz relative to 25–120 Hz was +4.5, +1.3 and +7.8 dB for the three players. The model formerly projected every low mode as if it moved along the drum axis. Separate the lowest movement, preserve the other rings and let more upper bass reach the overhead reflections. With Studio's 125 Hz overhead low cut the ratios went from about −7 dB to +3.1, +3.6 and +3.5 dB. The kick's two direct capsules were unchanged on twenty setup checks. There is still too little upper midrange in the overheads.

### Replaying MusicDelta

Pair [MDB Drums](https://github.com/CarlSouthall/MDBDrums) onset labels with [MDB Drums++](https://github.com/xavriley/MDBDrumsPlusPlus) MIDI within 50 ms for relative accents. Use a fixed seed for variations in position and force, Studio for most songs and Jazz for the acoustic jazz pieces. Match the RMS of the stereo kit stem per excerpt before adding the other stems back. Check the isolated kit too. This reconstruction misses some soft playing, fills and footwork. Near-identical samples recur on several tracks, so these are references for a produced sound.

Keep 80sRock, CoolJazz, Country1, FusionJazz, Punk, Reggae and Shadows separate during development. Compare the earlier render before the wire, cymbal and microphone revisions with the version including the pressure changes above. Measure mean-square level relative to the whole track after summing the drum channels to mono, with fourth-order Butterworth band passes. The table shows the median absolute gap from the drum stem, in dB.

| Set | 30–100 Hz | 100–320 | 320–850 | 850–2,100 | 2,100–5,500 | 5,500–12,000 | Peak/RMS |
|---|---:|---:|---:|---:|---:|---:|---:|
| 16 development tracks, earlier | 1.6 | 1.2 | 10.7 | 9.1 | 7.2 | 6.7 | 3.2 |
| Same tracks, revised | 1.0 | 0.7 | 2.4 | 3.6 | 2.1 | 1.3 | 2.4 |
| 7 held back, earlier | 1.1 | 4.5 | 9.0 | 7.2 | 4.9 | 4.9 | 3.6 |
| Same tracks, revised | 0.4 | 1.9 | 3.0 | 2.5 | 1.0 | 2.9 | 0.5 |

These numbers miss audible flaws. The Country1 cross-stick has a pitched metallic ping, the brush pattern on CoolJazz lacks the soft sweep between notes, and 80sRock has much more space behind the recorded backbeat. Once used to investigate those problems the seven tracks can no longer serve as an independent check.

### The cross-stick ping in Country1

Compare Country1 at 2–5.6 seconds with the same placements through Studio. Listen to Reggae with the wires released as a separate check. The sharp, pitched sound persists even when the main note is near the reference frequency. In the earlier model a resting tip produced no force peak, so the direct hoop strike bypassed the shell resonances used for normal taps.

The shaft now drives the shell and the hoop together. Most of the initial motion is along the second axis of those split modes. The head remains heavily damped under the hand, the shell less so. A short contact band near 5.35 kHz follows the stick hardness. These are effective parameters fitted to recordings. The [Zildjian playing exercise](https://ae.zildjian.com/wp-content/uploads/Zildjian_Drum_Method_Lesson_10.pdf#page=8) illustrates the resting tip, and [Woodhouse's stick measurements](https://euphonics.org/12-1-the-mechanics-of-bouncing/) show the effect of grip location on bending modes.

Measure the largest absolute normalized correlation between the close signal and itself delayed by 20–289 frames at 48 kHz, normalizing each overlapping pair separately. A strong repeated waveform gives a value near one. Use medians over 16 Studio strokes (four strengths by four angles) and the cross-stick groups above.

| Window | Virtuosity | Wires off | Big Rusty | Earlier | Revised |
|---|---:|---:|---:|---:|---:|
| 0–16 ms | 0.42 | 0.34 | 0.47 | 0.65 | 0.43 |
| 18–80 ms | 0.26 | 0.37 | 0.31 | 0.72 | 0.40 |

The revised click still peaks earlier than most recorded examples and has less low body than Big Rusty. Variations in the recording space are especially audible in Country1.

### Two brushes on one head

Try Brush ballad at 92 BPM on both Studio and Jazz. One fan follows an ellipse over two beats. A second fan taps independently. Both apply their load to the current modal velocities at their own positions. The selected brush width is retained, with a 95 mm fan for stick kits. The pattern leaves the kit settings untouched. Switch to Cross-stick for a sparse backbeat that makes the hoop easy to hear.

Compare the first 40 ms on the top snare mic of [Big Rusty](https://github.com/sfzinstruments/karoryfer.big-rusty-drums/tree/f07ce00df34a46b6b08375be56fe116cf15782bc) and [Swirly](https://github.com/sfzinstruments/karoryfer.swirly-drums/tree/c40dafe0011cb2e54c0c220ff0fa308a11fc60f5). Each has four repetitions per velocity layer. The ratio of 1.5–14.5 kHz to 110–360 Hz falls from the softest to loudest layer by 16.4 and 16.9 dB. Both kits come from one maker. ENST player two gives a smaller 6.8 dB change, with weaker trends on the others. A sublinear gain on the independent bristle noise changes the Studio response from a 0.7 dB rise to a 9.9 dB drop across 12 velocities and six contact positions. Actual brush loading is unknown.

The MusicDelta CoolJazz annotation contains 286 brush hits and no continuous gestures. The original reconstruction has long empty spaces even when all those hits play. Compare 4–8.5 kHz in gaps (at least 100 ms after a note and 32 ms before the next) with the first 34 ms of taps, excluding crashes within 1.25 seconds. The track gives −15.1 dB. On the new two-bar exercise, the first sweep was roughly −8 dB. The revised one gives −14.2 dB on Jazz and −14.3 on Studio. Replaying the opening 18 seconds of the song with estimated accents and independent sweeping gives −11.5 dB. Pedal attacks remain conspicuous. The original gestures, fan pressure and mixing are unknown.

### Closed hi-hat reflections

Compare the close mic, left overhead and dry mix separately on the three [ENST](https://perso.telecom-paristech.fr/grichard/ENST-drums/) funk 101 performances. Use the same strokes across renders, with enough clearance from other attacks. A glancing tip excites a different proportion of the two plates. Contact pressure damps the short bending-wave returns and the overheads pick up the tip more directly along the cymbal normal.

For 77 overhead strokes, the 40–70 ms level relative to the first 20 ms moves from −6.4 to −8.5 dB against −11.7 recorded. Its residual spread moves from 0.5 to 1.6 dB against 1.9 recorded. On the same players in three other grooves the difference narrows by only 1 dB. The close mic still has too much initial tick and too little 150–450 Hz energy compared with the recording, which includes bleed. Thirty-five isolated foot, open and shoulder controls across seven designs are unchanged. A tip return already in motion can still overlap the next hit.

### Mix presets

Use **Mixer → Mix presets** to audition the same drums through different desks. Copy A to B before changing B for a direct comparison. The master, percussion strips, individual microphone positions, phase choices, bleed, pan and mutes carry over. Studio restores the adjustable room with its existing dimensions. Balance still provides fader and low-cut adjustments separately.

- **Bright pop** lifts the hi-hat and crash, puts a short reflection behind the snare and keeps the kick mostly close. Compare Britpop at 5–8.6 seconds and Gospel at 13–16.6. Even with extra cymbal level the softest offbeats are easy to lose against the guitars.
- **Big backbeat** sends the snare into the wide Nashville impulse with a filtered return. Compare the first four backbeats in 80sRock. At 240–330 ms, the 350–2,500 Hz level relative to the opening four seconds goes from −34 to −21 dB against −21 recorded. At 3.2–12.5 kHz it goes from −42 to −28 dB against −36. The top still hangs on longer than the recording. A louder return with more kick send left audible bass pumping.

Listen to the isolated kit and again with the other MusicDelta stems, matching stereo drum RMS for the excerpt. The processing in those recordings is unknown. Neither setting changes how the instruments vibrate.

### Snare head interaction on off-centre strikes

The first diametric (1,1) motion has two lobes on each head. The [Scott and Morrison overview](https://acousticstoday.org/wp-content/uploads/2022/11/The-Acoustics-of-the-Modern-Jazz-Drum-Kit-E.-K.-Ellington-Scott-and-Andrew-Morrison.pdf) and [Wagner's two-head measurements](https://www.speech.kth.se/publications/masterprojects/2006/AndreasWagner.pdf) describe the coupled modes. Use the two tap frequencies in a symmetric squared-frequency matrix. Estimate the off-diagonal magnitude as 0.48 times their product times exp(−1.841 depth/radius). The coefficient and losses are approximations. The two resulting modes share the strike according to their batter motion. Their bottom projections drive the wires and receive the reaction, with opposite polarity for one mode. A centred tip no longer injects two independent tap tones.

In the ModalJazz reconstruction the 404 Hz peak weakened only partly when removing the resonant head tap from the pickup. Muting the stick and shell path separately exposed another strong contribution there and near 510 and 590 Hz. The contact path now scales with estimated compliance at equal film mass. Recheck on the top mic with six radii and twelve velocities. Use the stronger hits within 10 dB of peak 115–285 Hz power over the first 80 ms. Relative to that band, 470–760 Hz at 17–90 ms moves from −11 to −15 dB on Jazz and −13 to −16 dB on Studio. The measured medians span −15 to −20 dB on DRS, Crocell and Big Rusty centre and edge. The first four milliseconds still have more upper-midrange attack than most of the examples.

For another check use the 23 MusicDelta songs. Accept isolated notes with 55 ms clearance before and 100 ms after. Take medians within each song with four or more qualifying strokes, then across songs. In the 95 ms window beginning 5 ms before each snare annotation (14 songs), 320–850 Hz relative to full-band goes from −6.4 to −7.9 dB against −8.2. At 850–2,100 Hz the new snare still trails by 2.3 dB. Across **entire songs** the latter band gets worse, from 3.2 to 4.6 dB median absolute error. The kicks and hats also lack midrange. Previous render for this comparison predates the closed hat update. Actual kits, production, concurrent tails and stroke placement vary.

## Kick impact at the close microphone

The SM57 by the pedal in DRSKit has a pronounced knock. In the [DPA 4055 review](https://www.bonedo.de/artikel/dpa-4055-kick-drum-mic-test/) compare the first five strokes on the 24-inch Yamaha near the beater and the 22-inch drum from outside. The 850–2,100 Hz band in the first 15 ms relative to 30–135 Hz over 115 ms measures −7 and −22 dB respectively. These are different drums. The contrast motivates a position test, it cannot identify a distance law.

Project a short local pressure component from changes in beater load, the existing structural modes and face texture. Apply the same material attenuation to the load path to avoid exaggerating wood and hard rubber. A mic aimed near the point of impact hears more of this path. Moving it deeper into the shell reduces it. The spread and axial falloff are estimates. Only the close batter or inside tap receives this addition.

Repeat the damped 22-inch Bonedo comparison above. Over 115 ms, the revised felt and wood levels are −24.1 and −22.9 dB against −24.8 and −23.8 recorded. Using the same isolated MusicDelta criteria as the snare comparison, the 16 qualifying kick tracks move from −31.4 to −24.8 dB at 320–850 Hz against −22.9, and −33.8 to −26.6 at 850–2,100 Hz against −25.5. Across all 23 complete drum stems, the latter median absolute gap falls from 4.6 to 3.4 dB. The 2.1–5.5 kHz gap increases from 2.0 to 2.1 dB.

The [ENST paper](https://perso.telecom-paristech.fr/grichard/Publications/ISMIR2006_Gillet.pdf) identifies a Beyerdynamic M88 and shows a port in the front head. The exact capsule position is uncertain. Replaying eleven performances, compare strong strikes with at least 5 dB onset contrast in the first 60 ms. At 1.2–3.5 kHz relative to 150–450 Hz, the revised pedal-side mic is too bright at −7 dB against −21 recorded. Moving the virtual mic to 82% of shell depth gives −20 dB. Both configurations have too little lower midrange relative to the bass. Playback contains no recorded samples.

### Open hat between strikes

Listen to the third ENST player's funk 101 at 5.125 s and rock 113 at 9–12 s. The open stroke left a sustained whistle around 505 Hz. In rock, trying several gaps with the same annotated strokes gives distinct loose ticks at 12–23% and a long wash at 74%. The open label does not tell us the actual pedal position.

In the simulation, diffuse excitation kept feeding the lowest bending modes. Reduce that drive, let the middle register radiate as edge pressure falls, and keep the strong low note when the top plate clears the bottom completely. Route part of the short waves through the existing scattering network, with two dispersion stages for hats. The first trial with a single stage produced an overly regular echo.

Compare five Studio tip hits at radius 0.78 and strengths 0.28–0.88, 74% open, with five of player three's isolated open hits. In the 210–300 ms Hann window, the strongest 41 Hz interval below 4.5 kHz as a share of power above 250 Hz falls from −6 to −12 dB against −14 recorded. Fully open, the same measure is −7 against −5 on the wide-open recording. The upper shimmer also has more continuity. Compare 5.5–12.5 kHz in successive 80 ms windows beginning at 18 ms, smoothing the log power at 18 Hz and removing the 210 Hz trend. Median correlation increases from 0.27 to 0.67 against 0.65 recorded.

The seven MusicDelta songs with isolated open strokes show a smaller change in context. Relative to full band, the median 850–2,100 Hz component moves from −15.6 to −13.3 dB against −13.8. The 320–850 Hz component loses too much, from −13.2 to −16.0 dB against −13.9. Very quiet tip hits on a loose pair can still sound like tapping a bell.

### Pianissimo strokes on a loose pair

On ENST player three's rock 113, the repeated open notes beginning at 9.036 s sounded pitched even with a small 12–23% gap. The short-wave drive was proportional to impulse times a power of speed. Keep part of it linear in impulse while the pedal is released. The correction vanishes at full strength and at full closure.

Compare the 8–14 kHz share of 250 Hz–16 kHz in the first 100 ms with a Hann window. At 23% opening, radius 0.78 and strength 0.07 this moves from −22 to −7 dB. At strength 0.78 both round to −4 dB. The softest quarter by level in Big Rusty quarter-open and Virtuosity half-open measure −7 and −8 dB. The sets differ in mic position and stroke range. At strength 0.07 the revised signal is still more concentrated in the low ring than Big Rusty. The regression test uses first differences over 5–75 ms to exclude a fix that only changes the initial tick.

### Hearing the ride through the band

Listen to MusicDelta FreeJazz at 14–19 s and ModalJazz at 11–15 s, first on the drum stem and then with the other stems. The tip gets lost in the wash. A test with three narrow resonances brought it forward but left a conspicuous metallic note. A short spreading pulse driven by the actual contacts works better. It takes its colour from the existing tip filter. A nearby mic also sees more local pressure when aimed near the strike. The spread, gain and roughly 1.5 ms decay constant are empirical.

Use the mono fold of each stereo kit. Take RDC annotations with at least 63 ms before and 113 ms after to neighbouring annotations. In a ±28 ms search find the strongest millisecond in the two upper bands combined. Compare mean power from −1 to +3 ms with +4 to +22 ms. Across 308 strokes in ModalJazz, FreeJazz, FusionJazz, LatinJazz and Shadows, median contrast at 3.5–7.6 kHz went from 1.4 to 4.4 dB against 7.5 recorded. At 7.6–16 kHz it went from 4.5 to 6.2 dB against 9.2 recorded. The earlier render predates the quiet open hat correction. Shadows goes too far in both bands, and the real songs vary much more.

On the isolated Studio and Jazz overheads, the last five taps of the six-stroke comparison now give 8 dB at 3.5–7.6 kHz against 8–9 for the Sweetwater groups. Above 7.6 kHz the taps already stood out too much in isolation and still do, about 10 versus 6 dB. A louder noise spike would make that worse.

### Stick flex and the second note of an open snare

In [Bonedo's 24-microphone comparison](https://www.bonedo.de/artikel/snaremikrofone-24-mikros-im-vergleich/) listen for the pitch that comes forward as the first thump fades. The open 14 × 5½ cherry snare and the low steel drum with a spare head on top behave quite differently. [The video](https://www.youtube.com/watch?v=kbg495y7n3E) helps place the grille inside the hoop. [The overlay review](https://www.bonedo.de/artikel/big-fat-snare-drum-original-donat-und-snare-bourine-test/) also has a distinct second note on the unmuted 14 × 5 Jazz Festival and Supraphonic.

Use maple as a proxy, 275/340 Hz tap pitches, no damping, a top mic 4 cm up at 73% radius, 72° and proximity on. These are estimates. Use six alternating placements at 15–30% radius and four strengths from 0.52 to 0.91. Compare the strongest median spectral peak at 0–40, 20–90 and 60–145 ms. The open drum gives 192, 273 and 270 Hz across the 24 solo mics. The model went from 190, 195 and 270 to 189, 271 and 270. Power at 100–140 ms relative to the first 100 ms went from −17 to −8 dB against −7. The model still misses some attack at 305–720 Hz. Heavy damping still loses too much late sound compared with an actual second sheet of film.

Use the [held stick bending mode](https://www.speech.kth.se/publications/masterprojects/2006/AndreasWagner.pdf) on ordinary hits and rolls. A momentary loss of pressure during shaft vibration should barely excite the shell again. The recovery rate is an estimate. With the same estimated open setup at 27% radius and strengths 0.58 to 0.856 in 0.012 increments, the largest adjacent change at 1.4–4 kHz in the first 27 ms was 2.8 dB with flex and immediate retriggering, 1.1 dB with the revised contact and texture.

On the 14 qualifying MusicDelta songs above, 2.1–5.5 kHz moves from −12.6 to −11.8 dB against −11.2. At 850–2,100 Hz it only moves from −14 to −13.7 dB against −11.7. In the FreeJazz fill at 15–18.6 s the simulated backbeats still separate too clearly from the wash.

### Stereo placement in a band

Use **Mixer → Stereo width** to bring the kit towards the centre while leaving individual microphone geometry, pan and compressor detection alone. Mono folds the mix down after master balance and restores the chosen width on release. The setting also affects recordings. Double-click the slider to reset.

Compare RMS of (left − right)/2 to RMS over both channels. In MusicDelta Gospel the stereo difference sits at −25.7 dB. The replay at 100% gives −14.4 dB and 30% gives −24.7 dB. Rock gives −23.0, −13.7 and −23.9 dB respectively. FreeJazz and LatinJazz are effectively mono, while CoolJazz has −10.9 dB in the recording. On eleven ENST excerpts the wet mixes span about −17 to −12 dB and the overhead mics alone about −5 to −4 dB. These differences include production choices. Keep the original stereo mix by default.

### Body of the kick at the two close microphones

Listen to the first five DPA strokes on each side above, and the alternating beats in MusicDelta Rock. Increasing the strength of the opposed head motion alone left a gap in the lower midrange. The concentric modes already move considerable film. Their signed area produces pressure at a capsule even on a nodal circle. Approximate the magnitude of that contribution by f / √(f² + fc²), with fc = c / (2πr), normalized to the assembled drum note. This is a bounded approximation inspired by [piston radiation](https://www.acs.psu.edu/drussell/demos/baffledpiston/baffledpiston.html). It does not resolve the interior sound field. Keep the direct patch pickup, far-field filter, room, sympathetic drive and raw voice unchanged. [Fletcher and Bassett](https://physics.byu.edu/docs/publication/1492) studied a larger concert drum, so use the kit recordings for levels.

Across the 16 MusicDelta songs with at least four isolated kicks, the 130–320 Hz share of the first 95 ms window moves from −16.2 to −15.1 dB against −12.7 recorded. In the 11 ENST excerpts, with the mic 82% of the way from batter to front, 150–450 Hz relative to 60–150 Hz moves from −14 to −12 dB against −10 for the stronger strokes. Relative to that middle band, 1.2–3.5 kHz slips from −20 to −24 dB against −21. The gap is larger on softer notes. A first trial changing the shared pressure also coloured the overheads and drove the strong ENST strokes to −30 dB in the latter comparison.

### Timing the backbeat

Backbeat and Shuffle have a Feel control. Zero gives the original grid, velocities and contact points. At 70% compare the stick placement on beats two and four, the softer kick leading into four and the lifted right hand between accents. The same two bars repeat, so A/B comparisons use the same performance. Both bars start exactly on the grid. MIDI, hand playing and single-piece exercises keep their own timing.

Use pairs within 42 ms, subtracting the drum time from the closest hat or ride annotation. In MDB Rock the median snare pairing is +20 ms, in Grunge −9 ms and in Gospel −2 ms. For approximately evenly spaced cymbal triples (110–440 ms between strokes, consecutive intervals differing by less than 80 ms), the median absolute displacement of the middle note from the midpoint is about 5, 10 and 6 ms respectively. The three ENST funk 101 excerpts give 8, 4 and 6 ms. The close hat attacks near a kick or snare are stronger on two of those three performances. Annotations have timing error and include different articulations. Use the scale of the differences as a guide for an original phrase, without importing the performances.

### Closed-hat sustain and pedal loading

At very low tip speed the tight pair lost much of its shimmer, exposing a pitched knock. With more force the fading stick sound had little memory of the previous few milliseconds. Keep a small component of short-wave excitation even at full pedal pressure and return part of those waves across the bow. Let a stronger hit briefly unload the contact patch. The extra losses on light taps are an estimate. The model does not solve a spatial pressure field between the plates.

Compare 323 CHH events across the eleven ENST grooves, excluding other instruments from 54 ms before to 92 ms after the stroke. Use the close hat track filtered to 4.5–15.5 kHz. Compare RMS at 40–70 ms to the first 20 ms, split by estimated strength at 0.22 and 0.48. The three medians go from −12.1, −11.6, −12.0 dB to −15.5, −13.4, −12.2 dB against −17.0, −16.2, −11.3 dB recorded. The quietest group still sustains too long on the left overhead (−9.5 against −14.0 dB). Reducing reflection losses equally at every velocity made that group worse at −5.1 dB.

In the close track, take 32 ms Hann windows starting 2 and 38 ms after onset. At 6–12.5 kHz compare the log spectrum smoothed at 18 Hz after subtracting the 210 Hz trend. The three median correlations move from 0.14, 0.13, 0.13 to 0.24, 0.19, 0.19 against 0.22, 0.21, 0.24. In the mono kit mix from the 16 qualifying MusicDelta tracks, the median song correlation remained 0.30 against 0.24. The decay measure moved from −7.6 to −8.1 dB against −9.7. The close mic, overheads and combined kit need separate checks.

### Snare wire contact during the attack

Tested 72 Studio maple strikes (six radial positions × twelve velocities) against
paired top and underside microphones from Big Rusty, CrocellKit and DRSKit.
For stronger hits, the median time of the loudest 1 ms burst at 2.4–11 kHz
underneath moved from 19 to 24 ms. The three recorded medians were 44, 22 and
17 ms. At lower velocity it moved from 19 to 16.5 ms (recordings 23, 13 and 43).
The model now lets resonant head excursion suppress fine wire radiation while
the head is lifted. There is no fixed onset delay. The first 2 ms are still
comparatively bright on strong hits and these recordings disagree on how
the peak moves with dynamics. Treat the comparison as a check on the range
of behavior, not an identification of wire tension from a microphone signal.

### Layout checks and single-headed toms

The [Metal Machinery instrument list](https://www.toontrack.com/product/metal-machinery-sdx/)
informed the double-kick layout and nominal sizes. Each head has its own
state, so a second pedal on one head and a pair of drums are different tests.
The exact placement, tuning, materials and microphone positions are estimates.

The [ArtOfDrumming demonstration](https://www.youtube.com/watch?v=hf7Na9fpdI8&t=200s)
has a descending run with compression and reverb switched off. At 120–350 ms
the six dominant peaks were approximately 245, 203, 174, 130, 92 and 71 Hz.
The former open-shell model lost 44–50 dB by 300 ms on five of the six drums.
All six used a shared decay formula independent of size and tuning. A single
head drives air through the open end. The new model adds effective air mass
to the fundamental and uses the first diametric tap as the anchor for the
higher partials. Compare [Fletcher and Rossing, section 18.11, table 18.7](https://csclub.uwaterloo.ca/~pbarfuss/The_Physics_of_Musical_Instruments.pdf#page=524).
The depth dependence, mode weights and transient losses are approximations.
They also affect a tom set to Concert in a different kit.

With nine strike positions per tom and the same mic mix, the median level
in a 30 ms window starting at 300 ms was 15–28 dB below the first 30 ms.
The video gave 17–27 dB with a 10 ms onset search. The small drums still
have less energy in the 0.9–2.8 kHz band than the recording.
The room, head tensions and microphone gains are unknown. These six strokes
are a calibration reference, not an independent validation set.

### Tracking the falling pitch of a two-headed tom

Listen to the accents around 237.66 and 264.77 seconds in
[Art of Drumming's floor tom demonstration](https://www.youtube.com/watch?v=afrSVcDbkmE&t=235s).
The first 75 ms and a window of the same length starting 650 ms later give
roughly 93 to 81 Hz and 79 to 65 Hz. The head settings, force and processing
are unknown. On a simulated 16 × 15 at full strength, hold the batter tap
at 116 Hz and change the underside from 156 to 100 Hz. With damping at 2%
and the strike at 24% radius, these went from 88 to 78 and 69 to 62 Hz in
the earlier build. They now go from 92 to 79 and 75 to 63 Hz.

Use the cycle-average energy of each membrane mode to estimate stretching.
Only the film contribution of the compression mode counts. Preload depends
on both heads. Preserve the squared frequency separation due to the cavity
and keep the shell and air resonances fixed. This is still a reduced model.
[Nonlinear Effects in Drum Membranes](https://www.pure.ed.ac.uk/ws/files/16389380/Nonlinear_Effects_in_Drum_Membranes.pdf)
reports a smaller shift for a particular diametric mode at much higher
tension. A pitch track of the strongest bass peak is a different measurement.

For a broader check, compare the strongest peak between 0.82 and 1.4 times
the approximate note in 0–70 and 235–530 ms on the eleven DRS, Crocell and
Muldjord toms above. Simulate ten strengths at four radii per note. Group
by 37–320 Hz power in the first 83 ms relative to the loudest hit on each
drum, separately for recordings and renders. Median absolute error of the
per-drum pitch drops fell from 114 to 59 cents at −15 to −6 dB, and from
157 to 52 cents within 6 dB of the peak. The softest strokes still bend too
little. The velocity layers are uneven and the recorded mic positions differ.

The 34 EXA tuning pairs offer a separate check on the resting note. Across
strengths 0.4, 0.73 and 1.0, the median absolute error against the listed
pitch rose from 16 to 18 cents after settling (220–540 ms), and from 109 to
165 cents during the attack. The reference hits have no force labels. A hard
hit on a very slack head can still overshoot substantially.

### Snare width across three microphone mixes

In the [Art of Drumming wire comparison](https://www.youtube.com/watch?v=3F0EUBH-owA&t=234s)
each set gets four accents separated by ghost notes. The bottom and snare
mixes repeat the performances with different balances, so count each
performance only once. Measure 3.2–10.5 kHz mean power at 135–220 ms relative
to 35–95 ms. From 16 to 30 strands the median changed by +2.8 dB underneath
and +2.2 dB in the snare mix. In the Studio simulation with center accents
at 0.89 strength and lighter intervening taps this used to go the other way
(−2.4 dB underneath). Scaling the fine coil decay around 20 strands gives
+2.0 dB. The separate Sweetwater recordings have a smaller and inconsistent
difference. The loss is an estimate and high strainer tension can choke
even a broad bed.

A [split wire bed](https://www.daddario.com/products/equalizer-series-puresound-snare-wire)
leaves the center of the head clear. The same four moving lanes now sample
the film farther out, with a shorter vibrating length. The 17 mm example is
estimated from the close-up around 389 seconds. At 16 strands the difference
in underside wire level from four strikes on each neighboring Studio tom
was under 1 dB. There is no added gate or fixed sympathetic attenuation.

## Rimshot depth and stick loading

Compare the three groups of strokes in [Rimshot Lesson](https://www.youtube.com/watch?v=NrfX9kL93Ew&t=58s)
at 60–64, 80–83 and 92–95 seconds. The last group drives the head much
harder. As the contact approaches the taper, less energy reaches the low
note while a bright stick sound remains. Tip radii of 6%, 48% and 86% are
playing suggestions. The video gives no exact positions, stick speed or
mic gains. The recorded shallow strokes vary from a rim click to a ringing
note. The model assumes both surfaces make contact.

For a separate check, take the top snare mic from Virtuosity, Big Rusty
and CrocellKit. Align labeled rimshots at 7% of peak and keep those within
9 dB of each group's loudest first 50 ms. In a Hann window at 15–78 ms,
measure the strongest 52 Hz slice as a fraction of 850–2200 Hz power
(4 Hz bin spacing). Median concentrations were 38%, 16% and 18%.
For Studio at 12 strengths from 0.66 to 0.99, with angle in radians
0.62 × sin(1.91 × strike index), the classic shot went from 62% to 30%.
The hoop now excites the shell and snare anchors while its reaction changes
the speed and bending of the stick. The flex frequencies and losses are
effective estimates. The shallow ping still has a more uniform pitch than
the recorded examples.

### Kick felt strips

In the [ArtOfDrumming comparison at 10m20s](https://www.youtube.com/watch?v=QFWwD8uH5-Y&t=620s) the empty kick passage repeats an earlier take at a different level. Count it once. Compare the median ratio of late energy (215–375 ms) to attack energy (0–65 ms) over hits 1, 2, 5, 6 and 7 of each passage. The front strip reduces that ratio by 1.5 dB at 26–55 Hz and 5.5 dB at 110–190 Hz. A sealed 22 × 16 inch simulation with released beater, 35 Hz tuning and a front capsule at 19% radius gives 1.2 and 0.7 dB respectively. These dimensions and pickup settings are assumptions. The upper partials are already quiet in this simulation and it underestimates the change there.

Use a [2¼ inch strip](https://gibraltarhardware.com/products/sc-bf-bass-drum-felt-damping-strip) at 58% of head radius as a starting point. Integrate squared velocity shapes over the chord on each loaded head. The frequency-dependent drag is empirical and assumes continuous contact.

### Free-edge plate study

In **Calibrated**, both crashes and the splash use free circular plate frequencies and spatial modes for the resolved part of the sound. The ride, China and paired hats retain their fitted responses. A flat disc is a poor predictor of a folded rim, a thick cup or a pair in intermittent contact. The wash, directional stick impulse, contact feedback, radiation, nonlinear scattering and choke paths remain active. This baseline omits the bore and keeps the same eigenvectors for different drilling patterns. **Simulated** uses the separate construction solver described below.

**Mechanics.** See [Leissa, NASA SP-160, section 2.3](https://ntrs.nasa.gov/api/citations/19700009156/downloads/19700009156.pdf#page=18), [StruckKit's radial functions](https://github.com/erickampman/StruckKit/blob/24216c321f4ef514b421b793856583e594964940/src/Module/PlateModes.hpp) and [its curvature model](https://github.com/erickampman/StruckKit/blob/24216c321f4ef514b421b793856583e594964940/src/Module/Cymbal.cpp). Run `python scripts/drum_plate_modes.py` with NumPy and SciPy to regenerate the constants. The solver uses the determinant of bending moment and effective transverse shear at the rim for J and modified I Bessel functions. It skips rigid translation and tilt. For Poisson ratio 0.33 the first three squared roots are 5.262, 9.069 and 12.244. Normalize the signed radial shape and each angular projection so that integrating its square over the disc gives the existing 0.14 modal mass fraction. Keep the safety floor on mass for small, thin plates. Contact and pickup sample the same shapes as the display.

A scratch sweep to λ < 85 found 953 families, 221 below 40. On the 732 higher families the fitted WKB phase in StruckKit predicted flat bending frequencies within 0.069% median and 0.575% maximum relative error. Its asymptotic shape cuts off inside the turning radius. With a fixed 48-family budget we can precompute all the roots and keep the continuous evanescent tail. The runtime builds 257 radial samples per shape once. The flat bending component scales with thickness times λ² divided by radius². The extra stretching stiffness raises modes with many nodal circles more than rim-localized waves. The profile-to-rise mapping, taper, alloy speeds and hammering perturbation remain estimates.

**Comparison.** Start at e12c10d7. At 48 kHz compare frequency replacement alone, shape replacement alone and both together. Reserve the first eight angular orders for the hole-ring and rim calculations, then complete the first 16 lowest families and stratify the rest in eigenvalue order through λ² < 4400. Count both hat leaves together. Keep all active contact and scatter paths. Scale pressure by √(48 / families) in the larger banks to limit the change in contact mobility. A second pass tried different upper limits and a quadratic sampling schedule. The retained crash and splash use λ² < 3200, the linear schedule, a smaller coherent rim contribution on crash strikes and a stronger direct splash transient.

For the short isolated renders use default construction, first close capsule, two seconds, nominal diameters 18, 17, 19 and 16 inches scaled by 1.18 for rides, 0.59 for splashes and 0.8 for hats. Use strengths 0.73, 0.57, 0.84 and 0.67, angles 0 to 0.6 radians, radius 0.96 on crashes, 0.13/0.61/0.92 on rides, 0.87 on Chinas, 0.92 on splashes and 0.76/0.91 on nearly closed/open hats. Include a small radial variation. Reference sets contained 110 development and 55 reserved takes from the Paiste catalogue and two sampled hi-hats. Split catalogue product names together and reserve the second hat library. The reserved set is specific to this experiment. Earlier work used some of the same sources. Check separately against 22 Bonedo review excerpts including seven splashes, seven crashes and eight Chinas.

| Bank | Development distance | Reserved distance | Five voices median / p99 µs |
| --- | ---: | ---: | ---: |
| Previous 48 | 0.615 | 0.737 | 211 / 269 |
| Frequencies only 48 | 0.597 | 0.747 | 212 / 267 |
| Shapes only 48 | 0.711 | 0.763 | 216 / 300 |
| Both 48 | 0.655 | 0.741 | 217 / 274 |
| Both 128 | 0.682 | 0.658 | 546 / 657 |
| Both 256 | 0.706 | 0.726 | 1033 / 1258 |
| Both 512 | 0.771 | 0.758 | 2090 / 2655 |
| Retained hybrid 48 | 0.556 | 0.715 | 214 / 271 |

Distance is an exploratory diagnostic, with lower values closer to the reference medians. It is not a listening score. For each articulation compare medians divided by the reference median absolute deviation with floors to avoid tiny denominators. Average seven groups equally, then average articulations. Use attack (0–25 ms) and wash (60–160 and 260–460 ms) log band fractions at 175/1000/3000/6000/16000 Hz, peak density, line concentration, adjacent-spectrum similarity, attack relative to wash (0–15 vs 80–180 ms), and decay (250–450, 700–900 and 1350–1600 ms vs the first 200 ms). Use floors of 3 dB for spectra and contrast, 4/6/8 dB for decay, 0.65 octaves for peak count and 0.10 for similarity. Omit late line metrics and the last two decay windows for closed hats.

For line metrics take 140 ms Hann windows at 90 and 350 ms, with a second window 150 ms later. Normalize 200–10000 Hz power on a 5 Hz grid. Count local maxima separated by 25 Hz within 20 dB of the strongest and compare log2(count + 1). Measure the top 12 bins' combined share, the strongest line surviving within 10 Hz in the second window and the dot product of square-root spectra. On splashes the late surviving line fell from −14.45 to −19.21 dB, near −18.53 dB development and −18.99 dB reserved. Only two catalogue splashes were reserved. Across the seven independent review examples splash distance fell from 0.685 to 0.481. Crash distance there went from 0.731 to 0.680. The all-physical runs worsened China distance on those reviews. The 128-family version did best on the reserved set overall, but the advantage did not carry over to development or ride articulation consistently.

**Repeated hits and context.** Compare four 630 ms and eight 315 ms intervals after an initial hit against five Wild Crash patterns. The slow attack over the preceding tail moved from 6.03 to 5.25 dB (reference 4.68). The faster comparison went from 1.35 to 0.97 dB (reference 1.21). The slow swell at 90–170 ms relative to the first 35 ms is still too pronounced at 2.85 vs 0.74 dB. The first 20 seconds of the MusicDelta ModalJazz, FreeJazz, Grunge and SpeedMetal annotations replayed through the mixer showed little change in high-band error (under 0.02 dB change per song in mean absolute log-power error across 32 bands from about 3 to 15 kHz). The exposed splash difference is easier to hear than the change in a full kit. These clips cannot establish instrument identity, impact force or microphone response.

**Cost.** Ryzen 9 5900XT, optimized Rust, 1,200 blocks of 128 frames at 48 kHz, five voices ringing and restruck every 90 blocks. This times voice work only. The 512-family run peaked at 3,116 µs against a 2,667 µs block budget before room and mixing. A separate native-code microbenchmark of split oscillator stepping plus three pickup sums at 256 families took 155, 38 and 20 µs per voice per block in scalar, four-lane and eight-lane layouts. Disassembly confirmed packed vector operations. That excludes gathering, scattering, nonlinear contact and state synchronization. A second packed state representation is hard to justify at the retained size.

A separate full-engine stress run triggered all six cymbal slots together with alternating kick and snare every 45 blocks on preset 8. Include the kit's microphones, coupling, room and mixer, excluding device I/O and UI. Across three interleaved runs per version of 2,400 blocks each, the median of run medians moved from 710 to 720 µs and the median of p99s from 832 to 880 µs. Initial engine construction in a fresh process took about 2 ms longer to populate the shape table. These are host-specific timings.

### Full kit SIMD at 48 families

Run `cargo test --release --locked -p clip-workbench --lib drum_render_blocks -- --ignored --nocapture`. This times each 128-frame block at 48 kHz from strikes through Stream, including coupling, nonlinear contact, microphone paths, room, bus processing, peak and motion delivery. It excludes opening a device, waiting for a buffer, the device callback itself and hashing the output. The render thread supplies a queue, so a late block need not produce an audible gap.

Eight alternating runs of the scalar build (a707bf34) and the vector build on one logical CPU of a Ryzen 9 5900XT, Rust 1.98.1, release, default target. Each run had 2,400 blocks per workload. Times are in µs, medians of per-run percentiles and the largest single wall time. The block budget is 2,667 µs.

| Workload | Version | Median | p99 | p99.9 | Maximum | Late / 19,200 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Backbeat | Scalar | 429 | 498 | 617 | 837 | 0 |
| Backbeat | SIMD | 364 | 426 | 551 | 706 | 0 |
| Six cymbals plus kick or snare | Scalar | 740 | 869 | 1,069 | 1,353 | 0 |
| Six cymbals plus kick or snare | SIMD | 549 | 724 | 1,013 | 4,886 | 1 |
| All 19 pieces together | Scalar | 1,235 | 1,544 | 1,734 | 2,269 | 0 |
| All 19 pieces together | SIMD | 846 | 1,193 | 1,376 | 1,818 | 0 |

The isolated 4.89 ms stall is included. In eight additional runs with a thread CPU clock for each block, the maximum CPU times were 714, 2,003 and 1,667 µs, with no late blocks. That cannot establish the cause of the original outlier or guarantee a worst-case bound. The manual test now reports both clocks.

All three full-length stereo fingerprints matched across builds. The kernel tests also compare every modal coordinate against scalar stepping, including partial vectors and a separately filtered fundamental. The motion, contact and microphone projections share one set of columns. Accumulation order is significant because pressure feeds the next strike. Disassembly of the release test binary shows packed YMM multiply, add and subtract in render, contact, impulse and shell stepping, with no fused multiply-add contraction. The 21 structural pairs occupy 24 lanes with the last three silent. Fixed scalar resonators remain appropriate for individual ports, hoops and very small contact groups. The mixer prepares only active bleed paths, and room reflections skip directional terms only when all corresponding coefficients are zero. Combining the sympathetic pressure and attack passes cost more on the dense kit and was discarded.

### Membrane stiffness and passive vibration

The control clock runs during acoustic excitation, even when no direct hit has started a strike envelope. Every 64 active samples, the strain estimate uses the cycle-averaged energy of the moving film. It excludes rigid shell and independent air resonances. For each coupled mode, project the two diagonal film springs and the rank-one cavity spring onto the mass-normalized eigenvector. A fractional tension change multiplies the mode's squared frequency in proportion to the film share. The axisymmetric kettle mode uses its separate air and membrane terms. The measured resting pitches still include empirical loading. The two heads share a fractional stretch estimate and eigenvectors are held fixed during the bend. This replaces the earlier assumption of equal squared shifts on detuned toms.

Repeating the eleven-tom comparison above against 222c5897, the median absolute errors in pitch drop fell from 59 to 52 cents in the middle level group and from 52 to 38 cents in the loud group. On the separate 34 EXA tuning pairs, median error against the listed pitch stayed at 18 cents for 220–540 ms and rose from 158 to 168 cents for 0–70 ms. The latter measure includes the pitch bend itself. The reference tap strengths are unknown, and a hard simulated strike can still overbend a slack head. The three strength settings, time windows and search bands are unchanged.

### Pressure between instruments

The reference delay is the centre-to-centre flight time at 343 m/s, interpolated between adjacent frames with a minimum delay of one sample. At construction, each receiver integrates the signed motion of its surface against the spatially varying pressure. A 20 by 48 quadrature includes spherical spreading and the relative flight phase between each emitting face and each patch, evaluated at the resonance of each receiving mode. Uniform pressure integrates to nearly zero on a diametric pair. Rotating the incident field changes which component it excites. The worked metal calculation bins the solved signed displacement grid, with the missing material masked out and separate frequencies for the split axes. The compact sender uses the directivity of a circular piston, with a signed dipole term for a plate. The model follows the distinction between in-phase translation and cavity compression in [Gough's discussion of paired membranes](https://www.math.ucdavis.edu/~saito/data/auditory/gough_musical-acoustics.pdf#page=115) and the use of [incidence-dependent modal forces](https://doi.org/10.1016/0022-460X(66)90149-0).

This is a narrow-band force approximation. Face offsets rotate each narrow-band impulse about the centre arrival. They do not move the broadband wavefront. Each directed path retains up to sixteen families ranked by excitation, loss and radiation. The measurements immediately below used the original four-family limit. See the post-acoustics audit for the convergence comparison. High spatial frequencies outside the quadrature limit and independent shell resonances are omitted. The radiated signal is a bounded velocity proxy with a calibrated acceleration transient, not calibrated sound pressure in pascals. The receiver uses head participation and inverse mass, with empirical sensitivity for the snare cavity and the two lowest tom bands. The source and receiver projections are not exact adjoints. For stability the summed propagation gain is limited in both directions by attenuation alone. Every receiver reads the previous history before any instrument emits.

To compare with 6c824dff, measure power in a ±5 Hz band on each **unstruck** tom's top channel from 110–390 ms, relative to the first 80 ms on the struck drum. Take the median over the upper two thirds by level, then across receivers. Render eight velocities, with a 55 Hz kick, 185 Hz snare and three toms tuned approximately to the kit. The extra check uses 50 synchronized strokes from [Lars Muldjord's MuldjordKit 3](https://www.drumgizmo.org/wiki/doku.php?id=kits:muldjordkit) outside the two calibration sets.

| Kit and tom pitches in Hz | Excitation | Recorded dB | Previous dB | Projected dB |
| --- | --- | ---: | ---: | ---: |
| DRS 121, 77, 62 | Snare | −53.3 | −78.5 | −58.1 |
| Crocell 101, 75, 60 | Snare | −60.4 | −79.8 | −60.1 |
| Muldjord 115, 87, 62 | Snare | −57.3 | −73.0 | −58.8 |
| DRS | Kick | −38.8 | −40.7 | −40.7 |
| Crocell | Kick | −41.4 | −39.8 | −40.1 |
| Muldjord | Kick | −46.8 | −43.1 | −41.9 |

The largest improvement is the fundamental after snare strokes. The next band near 1.55 times the fundamental remains uncertain. On DRS the kick-driven response in that band fell from −45.2 to −49.2 dB against −37.6 dB recorded, and tom-to-tom response fell from −44.1 to −53.2 dB against −41.6 dB. In contrast, snare-driven upper-band response on Muldjord moved from −47.5 to −41.4 dB against −40.9 dB. The reference microphones also hear direct bleed, room paths and stand vibration. The simulated close channels here exclude bleed. Raising all coupling to match the upper bands would also amplify the already strong kick fundamental.

### Stands, capsules and first arrivals

The previous stage used a 1.8 m plan plus an instrument-class height difference for some delays and separate absolute heights for image sources. A low drum could send two different travel times over what should have been the same route. All positions now use metres from the left, back and floor of the room. Stage coordinates stay in saved kits. Only the placement transform converts them. The batter is the anchor on most drums, the shell centre on a kick. Tilt rotates the two faces and attached microphones together. The room bounds include the projection of the rim and shell depth. These are bounds and capsule checks, not a mechanical fit test for every clamp or stand leg.

The common path solver unfolds the source, checks each intersection in reverse order and keeps one image per edge even in the exactly centred case. It uses the departing direction for radiation and the direction back to the final reflection for the signed microphone pattern. The pressure at distance follows inverse distance outside the effective source radius. Close sound retains the calibrated local patch and proximity response with a first-order [Thiran delay](https://www.dsprelated.com/freebooks/pasp/Thiran_Allpass_Interpolators.html). Longer paths linearly interpolate adjacent history samples, which does attenuate the very highest frequencies at fractional delays. An internal mic receives its local projection rather than a second direct flight across the shell.

Each source produces a shared set of bands from complementary differences of low passes near 300 Hz and 2 kHz. Separate the axial low mode before filtering so that a hard side null stays a null. Snare wire and rear kick images use the second face. A reflection on a boundary with energy absorption α multiplies pressure by √(1−α). Profiles use the 125 Hz, average 500–1000 Hz and average 2–4 kHz columns from [Daikin Applied AG 31-010, table 11](https://tahoeweb.daikinapplied.com/api/general/DownloadDocumentByName/media/AG31-010_HVAC_Acoustic_Fundamentals.pdf#page=30). They are generic assemblies. Padded and thin carpets need not rank in the same order at all frequencies. The diffuser assumes a wood panel with estimated scattering fractions 0.05, 0.45 and 0.78. Scattering reduces the specular return and does not increase the absorption used for decay. The air term approximates [attenuation at 20 °C and 50% relative humidity](https://attachments.are.na/559608/dd2eece63c4d53a0d1175925afdf17c4.pdf#page=176). Phase shifts in the boundary impedance, edge diffraction and occlusion by other stands remain unmodeled.

| Quality | Own close return | Overhead images | Room images |
| --- | --- | --- | --- |
| Direct | None | None | None |
| Live | Floor | Floor | Six walls |
| Studio | Floor and strongest other plane | Six walls | Six walls and four strongest second images |
| Detailed | Six walls | Six walls and four second images | Six walls and all 18 second images |

Counts are per radiating face. Inter-instrument close bleed uses the direct sound and at most one floor return. A rug replaces the floor material only at a bounce on its footprint. Diffuse estimates use its clipped area. Floor and ceiling are two of the six planes. Delay storage spans 8,192 frames at 48 kHz, exceeding three diagonals of the largest supported 10 × 12 × 7 m room plus interpolation. The projector chooses images outside playback. During a move the renderer crossfades fixed positions for 5 ms with continuous emission history. A further drag replaces a pending destination while the current transition finishes.

### A common late field

An eight-line feedback delay network carries the late sound to all three microphone groups. Eight stratified locations on the boundary act as scattering directions. Each radiator reaches them with the same flight time, directional response and underside contribution used for image sources. Each microphone then observes its own set of fractional delays from those locations, including the signed response of its polar pattern. There is no random stereo width control. Coincident capsules with the same pattern and gain agree sample for sample.

Householder scattering with a cyclic permutation preserves energy before loss. The line lengths are distinct primes near fractions of the mean free path 4V/S with a contribution from the corresponding room dimension. For unit source pressure at one metre, the mirror density of a shell of thickness Δr is approximately 4πr²Δr/V. The 1/r² intensity cancels r². We divide the resulting 4πΔr/V among eight lines and excite them with its square root. This is a diffuse estimate after the first few flights. It does not model individual scatterers on the wall.

Each segment of length L has pressure gain exp(−ln(1000)L/(343 T60)). The room uses Eyring or an explicit artistic override. The initial and circulating paths use three bands. The last leg to the listener approximates absorption with its middle band. For the two one-pole crossovers in each loop, the producer fits gains at 125, 1000 and 4000 Hz using the actual complex filter responses. This limits [errors due to overlap between bands](https://dafx.de/paper-archive/2017/papers/DAFx17_paper_11.pdf) without adding a long filter chain. The response remains bounded during editing. Virtual positions crossfade over 10 ms and share the ringing delay lines. A delay change interpolates between two fixed reads with a single feedback step.

The room, overhead, kit spill and auxiliary percussion spill mixes travel through four identical SIMD lanes. Each custom spill row or partially isolated destination uses another lane with the same operator. The pattern, polarity, level and location of a microphone affect its readout only. Bleed scales other sources at injection. At zero bleed, a spot still hears its own early and late room sound. Internal capsules exclude both. Edits to sends affect future injected sound. A sound already in the room may continue to decay.

A measured pair replaces the complete room bus. It takes a dry mono sum of radiator contributions at fixed nominal incidence and the stereo IR supplies the direct arrival, reflections and decay. Its stereo geometry stays fixed when moving virtual mics. The close and overhead groups keep their adjustable room. Switching capture crossfades outputs for 30 ms, including the 256-sample convolution latency. The two renderers are never convolved in series. The three bundled IRs have a regression test against every source sample, including the final block. They do not provide a measured map of arbitrary positions.

The isolated diffuse impulse test uses three cascaded octave bandpasses, backwards energy integration and a least-squares fit from −5 to −25 dB. Values are seconds extrapolated to −60 dB, excluding direct and specular arrivals.

| Preset | 125 Hz target / measured | 1 kHz | 4 kHz |
| --- | ---: | ---: | ---: |
| Booth | 0.290 / 0.301 | 0.083 / 0.100 | 0.071 / 0.067 |
| Studio | 0.386 / 0.386 | 0.331 / 0.336 | 0.307 / 0.313 |
| Garage | 0.882 / 0.950 | 2.360 / 2.319 | 1.383 / 1.390 |
| Hall | 1.378 / 1.388 | 1.352 / 1.350 | 1.145 / 1.152 |

For the Studio impulse, moving the second identical capsule sideways by 0, 1, 10, 100 and 1000 mm produces broadband correlations of 1.00, 0.99, 0.63, 0.22 and 0.05 over 250 ms. This is a test of local coherence, not a prediction of correlation for a band-limited drum hit. A 20 ms approximation to [normalized echo density](https://aes.org/publications/elibrary/elibrary-page/?id=13819) counts samples above one RMS magnitude, divided by the Gaussian expectation 0.3173. From the first diffuse arrival, the Studio reaches 0.93 in the 30–50 ms window and Hall reaches 0.93 in the 100–120 ms window. A low-density arrival is expected in a larger volume. Eight directions remain a coarse approximation for moving a directional mic in the near field.

### Standing waves and the late-field crossover

The standing-wave switch replaces the low end of the **late** field. Direct signals and discrete early images keep their own delays. Live, Studio and Detailed retain up to 24, 64 and 128 rectangular modes respectively. Modes are ordered by frequency and a degenerate group at the cutoff is either retained whole or left out. The crossover is near 2,000√(T₆₀/V) Hz, limited to 240 Hz and reduced when necessary to keep modes through 1.5 times the crossover. Legacy manually damped rooms keep their previous selection until the switch is enabled.

Each product of three cosines has unit mean-square pressure over the room. Expanding it into eight signed waves lets the source radiate differently towards each wall. Each capsule takes the local pressure and a directional pressure gradient in quadrature, so an omni and a figure-eight can behave very differently at the same pressure node. The low-frequency radiation model keeps the opposite faces of the kick and snare and the front/back cancellation of the metal plates. It treats a face as a compact source.

The room Green function uses a residue of 4πc²/V for a monopole referenced at one metre. The modal continuation starts one room diagonal plus 32 samples after emission, retaining phase and attenuation accrued in this interval. Triangular decimation and linear interpolation fit inside that extra delay. The bank advances at 3 kHz. Signed coordinates are shared by microphones, with independent vector lanes for different mixer sends. Moving a microphone preserves the ringing modes. Changing dimensions matches old and new states by the three mode indices during the crossfade. The change represents editing a room at rest, so motion creates no continuous Doppler shift.

In surface mode, decay follows [Rindel's wall encounter rates, equation 8](https://odeon.dk/pdf/A26-ActaAcustica_102_2016_Rindel.pdf#page=2), plus air loss. The floor uses the integral of squared pressure over the clipped rug footprint. The model assumes real, angle-independent reflection coefficients, rigid mode shapes and a rectangular enclosure. Phase shifts in the wall impedance, low-frequency scattering and damping by equipment inside the room are unresolved. An axial mode can consequently ring for much longer than the average field. For example the Brick studio depth fundamental at 26.38 Hz has a predicted 5.02 s decay between brick and drapes. The width and height fundamentals are 34.30 and 53.59 Hz with 0.60 and 0.25 s decays. Manual mode gives all resonances the specified T60.

Fourth-order Butterworth low and high branches give complementary **power** for the modal and diffuse tails. A sine sweep test checks the sum of squared gains. A second test compares the resulting tail with a separate long image-source sum. For 16 source positions and two omni receivers each, enumerate mirrored cells reachable in 500 ms, multiply the corresponding 125 Hz wall pressure gains once per bounce, divide by distance and interpolate the delay between adjacent samples. Exclude paths shorter than the common modal gate. Average squared DFT magnitudes over placements and bins within 0.75–1.25 times the crossover. All three columns use the same 48 kHz, 24,000-sample window and unit impulse at one metre. Values in dB are transfer levels.

| Room | Crossover | Long image sum | Standing waves on | Diffuse only |
| --- | ---: | ---: | ---: | ---: |
| Booth | 101.7 Hz | 4.50 | 3.42 | −2.51 |
| Brick studio | 104.3 Hz | 0.91 | 0.70 | −2.70 |
| Studio | 104.3 Hz | −1.44 | −2.27 | −3.56 |
| Garage | 115.5 Hz | 7.23 | 6.25 | 4.24 |
| Hall | 57.2 Hz | −1.29 | −2.29 | −3.07 |

These are model comparisons. The largest crossover discrepancy is 1.08 dB. Individual peaks farther down can differ more, especially the Studio depth mode. Neither calculation establishes the response of a real room. The isolated rendered width-mode test also checks the measured pitch and decay, source and receiver nodes, reciprocity, earliest arrival and all sixteen offsets of the decimation grid.

### Sound reaching another instrument via the room

With **Reflections excite other drums** enabled, pressure can reach a receiver along a first-order image path as well as directly. This option is off by default. In Live quality each instrument nominates its strongest floor path. Studio adds its strongest other surface. Detailed takes up to two floor and four other paths per instrument. The union is reciprocal, so an instrument can receive additional nominations from its neighbours. Ranking uses spreading, the three pressure bands at the bounce, and the angle to each metal plate. Direct quality, open boundaries and absent instruments yield no such reflections.

Each image mirrors the emitting surface and its face separation through the actual bounce plane. Signed overlap with each receiving membrane or plate still selects four resonant families. The two-pole wall response is evaluated as a complex transmission coefficient at each receiving frequency before ranking, including the phase shift of both filters. This narrow-band approximation keeps just a fractional delay and a small matrix of impulses in playback. Both directions share distance and material losses. The same attenuation-only row and column bound includes direct and reflected links together.

This graph has no microphone, room-send, gain, solo, recorded-IR or compressor inputs. A two-piece fixture checks the extra kick-driven snare response against the floor flight time, including with every microphone disabled. The local rug changes that path only if it covers the bounce. Other tests exercise a low ceiling, complete absorption, full-coupling rolls and 19 coincident placements. This is a sparse approximation. There is no self-image feedback, no mechanical coupling between the auxiliary percussion bank and the main kit, and no late reverberant feedback into the resonators. In particular, turning on room modes changes the sound reaching a microphone without closing a feedback loop through mixer sends.

### Solving a particular cymbal

The **Simulated** path starts with a shell of revolution. The bore, hub support, crown, bell, lip, taper and alloy enter the mass and stiffness forms. A meridional Kirchhoff–Love element retains motion in all three cylindrical directions, including in-plane inertia. The first solve separates angular orders on the smooth blank. A second Rayleigh–Ritz projection couples orders through the angular moments of the actual cut, formed and worked surface. Repeated sectors keep independent symmetry blocks. An off-axis cut can couple the entire reduced basis. Modes are normalized against the remaining mass.

For dense practice patterns the projection averages fine perforations into local mass and stiffness. Hit tests still see individual openings. Hammer marks contribute both a change in shape and a separate estimated stress field, motivated by the distinction in [Kuratani et al.](https://doi.org/10.1088/1742-6596/744/1/012110). A local Airy stress function represents compression and the surrounding change in hoop stress. The controls describe a finished plate. They cannot predict the residual stress from a particular hammer blow or the effects of heat treatment. Very local modes around punched edges can be missed by the smooth trial basis.

Playback retains 48 paired families, shared between the sheets of a hi-hat. The solved displacement field supplies contact, strike, pickup, pressure and surface motion. The spatial table has 40 radial intervals and 96 angular samples. The unresolved wash uses the estimated population outside the retained set. Finish coefficients do not apply another empirical frequency split to the solved branches. A rotated cut should rotate the response. Tests also distinguish residual stress from relief and check sensitivity to perforation size and symmetry.

The editor waits 180 ms after a construction edit, solves on a worker and caches up to twelve results. Mic, grip and pedal changes reuse the solution. The previous complete construction stays active while a job runs. At handoff the ringing bank releases into the same paths over 2,304 samples (48 ms). Only the live bank takes the next strike. Rapid recalls coalesce to the latest waiting bank. This bounds the work and avoids transferring an arbitrary vector of modal amplitudes between incompatible bases. Long tails from the old geometry are deliberately shortened.

**Checks against metal and recordings.** The flat free-disc test compares with Bessel roots. The separate [eight-inch brass splash measurement](https://doi.org/10.3390/vibration7010008) uses the meridian in Fig. 2c, a 1.2 mm sheet and the test's clamped hub. Match Table 3 by angular and radial order. Across the first ten modes mean absolute relative frequency error was about 4.2%. The regression limits are 5% mean and 11% individually. This checks the blank solver for one measured profile. It gives no comparable tolerance for perforated, hammered or paired instruments.

Repeating the two-second catalogue comparison above with the same strikes, source positions and grouping gives the following mean distances. Lower is closer. The earlier and current columns compare the two room paths with the same construction choice.

| Plate choice | Earlier, 110 takes | Current, 110 takes | Earlier, 55 reserved | Current, 55 reserved |
| --- | ---: | ---: | ---: | ---: |
| Calibrated | 0.557 | 0.557 | 0.715 | 0.719 |
| Simulated | 0.502 | 0.507 | 0.704 | 0.706 |

The current reserved ride-bow distance falls from 0.86 to 0.55 when switching to the solved plates. Open hats move the other way, from 1.08 to 1.38. The small pooled difference masks this tradeoff. The reference products and modeled constructions are only approximate matches. Keep both options available.

### Contacts, event timing and levels

Each instrument has room for four simultaneous tip or beater bodies. With contact patches P and modal mass M, the contact mobility P M⁻¹ Pᵀ retains the signed off-diagonal terms. The impulse of one hand therefore changes the surface speed felt by another. There is one ringing instrument. A fifth contact favors releasing the oldest unheld body and applies an unprocessed blow before reusing its slot. This bounds contact duration under overload, independently of the event recorder.

The per-frame scratch log reserves 72 entries for ordered control changes and contacts, including a burst of 32 live inputs and sequencer events. Takes retain up to 65,536 performance events. Overflow marks the take as stereo audio only and disables performance replay. The live input and recorded event limits are separate. The pedal path updates the moving sheets and their dependent coefficients without rebuilding static mic routes. Strike checks dispatch the same articulation as a live hit from rest. A trial cannot reproduce pre-existing vibration from a preceding note.

The master trim and mute apply to the mix and raw monitor. Peak overload is detected before the optional soft knee at 0.85. The meter tracks the final sample magnitude. Disabling protection preserves over-unity float samples. Neither reading estimates intersample peaks.

### Full performances with the room enabled

In this comparison and the historical timing tables below, Studio denotes the original room, now called Brick studio.

Compare the pre-room engine at `8cac2fdb` and the geometry engine at `0e3eb9f8` with the same event streams and solved plates. Use the first 20 seconds, or the available duration, of all 23 MusicDelta drum stems in [MDB Drums](https://github.com/CarlSouthall/MDBDrums). Use the annotated subclass and approximate velocity from nearby MIDI where available, with repeatable variation. Omit unmapped tambourine hits. Use matching kit styles, convert the references from 44.1 to 48 kHz and fold both sides to mono. Weight titles equally. The seven reserved titles were FusionJazz, CoolJazz, Country1, Shadows, Punk, 80sRock and Reggae. These recordings have also been used in earlier studies.

Measure each band's power relative to the excerpt using fourth-order Butterworth bandpasses with edges at 30, 100, 320, 850, 2,100, 5,500 and 12,000 Hz. Measure broadband log energy in disjoint 10 ms frames with a −60 dB floor. For high frequencies use a 3,072-sample Hann window every 480 samples, normalize the roughly 3–15 kHz region by its mean power, then sum into 32 linear frequency groups. Compare the log of the group sum over time and the mean absolute error of individual log group powers.

| Titles | Six-band error, dB ↓ | Broadband correlation ↑ | High-band correlation ↑ | High-band group error, dB ↓ |
| --- | ---: | ---: | ---: | ---: |
| 16 development | 2.729 → 2.168 | 0.780 → 0.744 | 0.801 → 0.812 | 9.846 → 9.860 |
| 7 reserved | 3.325 → 3.179 | 0.753 → 0.705 | 0.781 → 0.778 | 13.537 → 13.554 |
| All 23 | 2.910 → 2.476 | 0.772 → 0.732 | 0.795 → 0.801 | 10.969 → 10.984 |

Broad spectral balance improved on 16 titles. Short-time dynamics generally moved farther from the recordings. To isolate the change, use sliding 10 ms windows at a 1 ms hop. Also compare the 94–114 ms tail with the first 25 ms peak for hits separated by at least 65 ms before and 135 ms after. Aggregate the per-title tail estimates in dB.

| Signal | Sliding correlation | Tail relative to attack, dB |
| --- | ---: | ---: |
| Recorded | 1.000 | −12.22 |
| Earlier | 0.790 | −14.62 |
| Earlier raw | 0.769 | −16.63 |
| Current raw | 0.767 | −16.20 |
| Direct | 0.796 | −16.19 |
| Studio early arrivals only | 0.792 | −15.77 |
| Studio with standing waves off | 0.792 | −14.15 |
| Studio with standing waves on | 0.745 | −10.03 |
| Booth | 0.798 | −16.07 |

Most of the extra sustain here comes from the Studio low-frequency field. The raw change is much smaller. Changing rooms can reverse the comparison. Without measured rooms, exact tunings, microphone positions and original bus processing, these data cannot isolate a universal correction to a particular instrument. In level-matched listening with the drum parts replaced in Grunge, SpeedMetal, ModalJazz and FunkJazz, the more pitched kick and softer snare attack are most apparent in dense rock passages. The differences are harder to pick out under the jazz ensemble. These are listening notes from approximate mono substitutions. The backing separation and levels are estimates.

### Full-engine cost with physical geometry

These are wall times in µs on the shared Ryzen 9 5900XT host (one logical CPU, release build, 48 kHz). The tests use the playback iterator, including dispatch and metering. They exclude hardware I/O, time waiting on a device, construction solves, UI preparation and output hashing. A missed block budget here does not establish a device underrun. Other work was running on the host. The maxima are observations rather than worst-case bounds.

Run the manual matrix with `cargo test --release --locked -p clip-workbench --lib drums::sound::timing:: -- --ignored --test-threads=1 --nocapture`. Each row spans 307,200 samples for each block size. Reading left to right, there were 9,600, 4,800, 2,400 and 1,200 blocks, respectively. The budgets are 667, 1,333, 2,667 and 5,333 µs. Every row produced a matching stereo fingerprint across all four block sizes.

- **Groove** plays the stock loop. **Formed** strikes all 19 instruments every 120 ms with a buried kick and uneven snare and tom tuning. Both use the solved kit with hand-worked surfaces, clustered hats with a wavy bottom, a practice ride, two different crashes, a 51-hole China and a Swiss splash.
- **Pedal** adds 1,000 CC4 events per second. **Spill** also turns up every microphone bleed path. Each named room row uses that entire workload. **W** enables standing waves. **R** adds reflected inter-instrument excitation.
- **Earlier** uses the pre-room implementation at `8cac2fdb`. **Current** uses `0e3eb9f8`, before the final editor and startup reuse changes. Each cell gives **median / p99 / p99.9 / maximum · missed blocks**. Wall times are rounded to the nearest µs.

| Workload | 32 frames | 64 frames | 128 frames | 256 frames |
| --- | ---: | ---: | ---: | ---: |
| Earlier Groove | 104 / 137 / 226 / 2689 · 1 | 211 / 262 / 433 / 492 · 0 | 424 / 732 / 776 / 1040 · 0 | 857 / 1693 / 2576 / 2692 · 0 |
| Earlier Formed | 227 / 312 / 528 / 891 · 5 | 456 / 753 / 880 / 1081 · 0 | 907 / 1308 / 1380 / 1397 · 0 | 1806 / 2432 / 2587 / 2596 · 0 |
| Earlier Pedal | 234 / 373 / 568 / 713 · 1 | 462 / 790 / 888 / 969 · 0 | 927 / 1442 / 1845 / 1933 · 0 | 1844 / 2661 / 3120 / 3151 · 0 |
| Earlier Spill | 232 / 398 / 582 / 959 · 7 | 468 / 843 / 1052 / 1230 · 0 | 937 / 1559 / 1754 / 2003 · 0 | 1863 / 3100 / 3669 / 3774 · 0 |
| Current Groove | 184 / 319 / 358 / 509 · 0 | 380 / 645 / 702 / 716 · 0 | 774 / 1289 / 1376 / 1407 · 0 | 1554 / 2559 / 2723 / 2740 · 0 |
| Current Formed | 406 / 683 / 794 / 1053 · 106 | 780 / 1161 / 1370 / 2118 · 8 | 1538 / 2315 / 2599 / 6494 · 2 | 3137 / 5010 / 5194 / 6488 · 1 |
| Current Pedal | 392 / 655 / 790 / 1150 · 87 | 798 / 1208 / 1350 / 1716 · 8 | 1560 / 2356 / 2961 / 3060 · 4 | 3222 / 4615 / 4878 / 5681 · 1 |
| Current Spill | 410 / 724 / 1020 / 1335 · 193 | 799 / 1262 / 1507 / 1743 · 26 | 1673 / 2604 / 2886 / 3361 · 14 | 3156 / 3981 / 4717 / 4742 · 0 |
| Direct | 295 / 573 / 745 / 2629 · 34 | 614 / 1004 / 1130 / 1609 · 2 | 1181 / 1781 / 2238 / 2506 · 0 | 2381 / 3166 / 3304 / 3322 · 0 |
| Live + W | 365 / 474 / 728 / 806 · 53 | 731 / 1274 / 2084 / 2694 · 32 | 1490 / 2420 / 3336 / 5839 · 11 | 2984 / 3696 / 3805 / 3838 · 0 |
| Studio | 392 / 646 / 962 / 1451 · 83 | 798 / 1293 / 1751 / 4724 · 35 | 1632 / 2163 / 2557 / 2653 · 0 | 3161 / 3987 / 4397 / 5093 · 0 |
| Studio + W | 414 / 681 / 872 / 1870 · 103 | 834 / 1198 / 1299 / 1611 · 2 | 1628 / 2165 / 3177 / 4440 · 4 | 3173 / 3940 / 4724 / 7037 · 1 |
| Studio + W + R | 400 / 576 / 751 / 880 · 56 | 818 / 1195 / 1452 / 1799 · 14 | 1724 / 2255 / 2439 / 2538 · 0 | 3273 / 3996 / 4176 / 4285 · 0 |
| Detailed | 440 / 1058 / 2154 / 4396 · 1420 | 876 / 1246 / 1341 / 1540 · 6 | 1645 / 2169 / 2598 / 3742 · 1 | 3513 / 4274 / 4443 / 4462 · 0 |
| Detailed + W | 427 / 590 / 771 / 1219 · 68 | 851 / 1351 / 1389 / 2072 · 55 | 1720 / 2230 / 2423 / 2448 · 0 | 3569 / 4748 / 5519 / 5526 · 2 |
| Detailed + W + R | 473 / 627 / 844 / 1092 · 75 | 987 / 1312 / 1399 / 1589 · 43 | 1978 / 2496 / 2777 / 2899 · 5 | 3927 / 4719 / 5572 / 5618 · 2 |

The current 128-frame Formed maximum of 6,493.5 µs included 6,465.3 µs of render-thread CPU time. Scheduling delays alone do not explain it. A separate run with the same output fingerprint measured 1,466.2 / 1,942.7 / 2,097.9 / 2,171.5 µs, with no misses and a peak thread time of 2,168 µs. Moving a mic and the pedal every sixth block and switching cached banks every 450 blocks gave 1,588.2 / 2,473.5 / 2,677.7 / 2,766.1 µs with five misses. The extra paths and resonances have a measurable cost. The stock groove leaves considerably more headroom than the simultaneous 19-piece exercise.

### Work avoided during edits

For 129 edits per control, reusing the room spectrum and unchanged pressure projections cut median Studio preparation time from about 177 to 4 µs for a send, 183 to 10 µs for a level and 221 to 51 µs for a mic angle. The corresponding Detailed values were 220 to 5, 229 to 12 and 276 to 63 µs. These measure preparation alone. A real resize still invalidates the room and cost about 50 µs more in these runs. Reusing the same ringing field across a mic move kept the rendered fingerprints unchanged. Returning removed instruments' delay histories to the producer reduced median time to retire 13 of 19 positions from 212 to 13 µs.

A separate thread-local allocator probe observed zero allocations or frees on the rendering thread over 61,440 samples with 480 live edits, all 19 pieces, worked plates, maximum spill, Detailed reflections and continuous CC4. This checks the exercised paths only. The editor and solver allocate normally. The final cold-start test compares 6,500 samples against an already mounted kit starting with a vented hat and pedal motion. A fresh release render of all 120 comparison WAVs matched the files from before the editor and startup changes byte for byte.

### Post-acoustics audit against `f837ab643`

**Mallets.** Changing a timpani mallet previously left the old weights and lifetime on the kettle. The common resonator now uses the soft reference and a 5.4 s starting lifetime before construction losses. Strike coloration lives at contact. No ongoing vibration changes decay when the player picks up another mallet. Each of the four live selections from rest matched a fresh kettle sample for sample over 12,000 frames. Stick, tip, rim tip and buried-beater controls are read during playing. Aperture has its own continuous update. Capsule settings, polarity and levels update pickup projections or routing independently.

**Publication.** A third solved or analytical plate can arrive before the previous 48 ms release completes. The active plate keeps its incoming pressure row when the first replacement queues. Later queued edits replace the pending bank and its projected forces together. The previous row is swapped back through producer-owned storage. While waiting, other changes to this receiving row can lag by the remainder of the release. Detached tails radiate but receive no further pressure. Tests compare the rows themselves through successive solves, analytical switches, microphone motion, snare drive, hi-hat pedal travel and removal. Smooth output alone would have missed the mismatch.

**Pickup and inspection.** Direct cymbal overheads and close spill now use the same three pressure bands as the image paths. For axial direction cosine u, the gains are u, 0.78 + 0.22 |u| and 0.48 + 0.52 |u|. The unit-pressure test checks equal and opposite integrated arrivals above and below the plate, cancellation in the plane and a nonzero short-wave transient. It runs on a level analytical plate and a tilted asymmetric solve. The overheads still scatter phase and emphasize the initial bow and tip components. The low room modes use only the low band. The mechanical transmitter still uses a signed compact dipole and finite-piston factor. The mesh informs modal emission and pressure reception, but predicting angle-dependent far-field radiation per eigenfunction would require signed, frequency-dependent surface velocity for each mode. Multiplying the summed pressure by a second modal directivity would count the same radiation twice.

The chart predicts a unit pressure input before mixer sends, level, polarity switches and EQ. The direct spot input is the local face signal. For early images the selected face emits unit air pressure. These independent inputs exclude motion-dependent local averaging, axial subtraction, impact, wire and bow spectra. The chart includes the close all-pass delay and proximity pole, aligned overhead times, rear impact delay, overhead phase diffusion and kick high-pass response. Spot spill uses the front source, its effective spreading radius and at most a floor bounce, even in Detailed. Internal capsules have no wall images. The virtual pair is labeled as a preview during measured stereo playback. Tests compare complex DFTs against the actual time-domain taps, including snare and cymbal spill at Studio and Detailed, within 0.0002 absolute pressure.

**Isolation.** On the late field, each external close capsule keeps its intended source at unity. Other sources enter at bleed times their individual send within the same instrument group. Closing a send leaves already launched sound free to decay. Internal capsules still have no diffuse pickup. Mechanical excitation sees none of these sends. At full bleed with uniform sends the two spill groups can still share the room and overhead SIMD pack. Partial or custom sends use one lane per destination through the same linear operator. In an alternating before/after test with all sources restruck every 45 blocks, 128 frames and bleed 0.8, the 13-piece median rose from 842–856 to 945–955 µs. For 19 pieces at unity it stayed around 1.4 ms. At zero bleed the 19-piece median rose from 1.18–1.20 to 1.34–1.38 ms. These isolated comparisons preceded the quadrature change. Direct quality remains the completely dry option.

#### Pressure convergence

For each receiving surface, place a snare 0.53 m radially and 0.28 m along the surface normal, at twelve equally spaced azimuths starting on the local radial axis. Use the default kit placement axes. For solved metal, replace the default crash’s top design with Six, Uneven, HandWorked or Practice. For the tom, change batter lugs 3 and 1 (zero based) by +120 and −90 cents respectively. Compare direct and floor paths separately. Use both faces in the summed squared generalized loads. For the waveform, inject one unit front impulse and render 8,192 raw frames at 48 kHz. This tests the projected receiver in isolation, without the network gain limit, microphone processing or a played note. The reference retains all eligible families at 40 rings × 96 angles. All variants keep the existing ka ≤ 9 and membrane family cutoffs.

| 20 rings × 48 angles | Mean direct force energy retained | Floor | Mean absolute band error |
| --- | ---: | ---: | ---: |
| 4 families | 87.0% | 84.1% | 3.63 dB |
| 8 families | 90.9% | 96.6% | 1.59 dB |
| 16 families | 96.3% | 99.5% | 0.30 dB |
| Adaptive, up to 16 | 96.3% | 99.5% | 0.33 dB |

Force fractions divide by all eligible loads at the same quadrature, averaging the seven surface ratios equally. Band errors compare against the finer reference after summing spectral power over angles, with boundaries near 200, 500, 1,000 and 2,000 Hz. The old 8 × 24 grid with four families gave 5.17 dB. Even with 48 slots the analytical crash had 181% relative waveform error on that grid. Increasing angular resolution alone to 48 at eight rings and sixteen families gave 54%, then twenty rings gave 6.7%. A uniform-field regression rejects spurious net loads on opposed analytical lobes.

| Receiver | Mean retained | Direct or floor, lower force fraction | Relative waveform error |
| --- | ---: | ---: | ---: |
| Floor tom with +120 and −90 cent lug offsets | 7.0 | 100.0% | 0.2% |
| Analytical crash | 8.2 | 99.9% | 6.9% |
| Analytical ride | 9.2 | 100.0% | 0.9% |
| Six holes | 14.2 | 99.4% | 3.4% |
| Uneven cutouts | 16.0 | 91.8% | 10.3% |
| Hand worked | 11.7 | 100.0% | 4.4% |
| Practice sheet | 16.0 | 82.9% | 8.2% |

The error is the mean of the two path-wise RMS differences divided by reference RMS over all angles. These are numerical convergence measures. They do not establish perceptual equivalence. Directional variation matters. The coefficient of variation of direct response energy over angles was 0.07 for the analytical crash and 0.64 for the hand-worked plate, including the source orientation. Above 2 kHz the reference reflected responses ranged from −36.1 dB relative to total for the analytical crash to −7.7 dB for the practice sheet. The actual floor return can be very quiet after path loss.

Discarding pairs solely by predicted reradiation left only 6.6% of generalized force energy in the worse tom path and raised relative waveform error to 93.4%. Keep the largest sixteen by radiation score, then trim the weakest SIMD pairs only while both cumulative score and squared load discarded remain below 0.05% of their respective shortlists. That bound applies inside the shortlist. The uneven cutouts and practice sheet show why it cannot guarantee 99.95% of all available force. Accumulation stays ordered. Full-sympathy roll decay and crowded-network gain bounds are separate stability tests.

Median of seven mean single-link preparation times rose from 56 to 269 µs before caching patch coordinates and omitting unused faces. In a standalone 19-voice repeated-strike probe at unity bleed, medians were approximately 1.43, 1.59, 1.76 and 1.73 ms per 128 samples for four, eight, sixteen and adaptive families respectively. Adaptive retention saved little time in this stress case. It avoids scattering negligible drives into otherwise inactive oscillators. These are separate runs under varying host load.

#### Why the original Studio rang

At the corner of a rigid rectangular box the expected complex modal coordinate times the omni pickup is

`4πc² · 2^d · exp((−3 ln(10)/T60 + iω)t) / (Vω Fs)`

for an impulse of unit front pressure at one metre. Here d counts nonzero order components, V is volume and Fs is the audio rate. The pressure is the imaginary component. The directional velocity pickup reads the real component in quadrature. In 4 and 6 m cubes at Live and Detailed budgets, the actual launch, triangular 16:1 decimation and pole steps agreed within 0.002% of the undamped amplitude per retained mode, including all three equal-frequency fundamentals. The test centers the pulse on a decimator tick. The normalized triangle then contributes 1/16, cancelling the 16 in the low-rate pole residue. Separate tests sweep all sixteen offsets, measure the directional transfer through interpolation and crossover, and check pressure nodes against velocity maxima. Mode count changes bandwidth. There is no per-bank normalization or all-mode gain knob.

The onset gate is one diagonal flight plus a decimation interval, with one further interval of interpolation latency accounted for in the pole phase and attenuation. The diffuse and modal filters partition late power. A diagonal is a causal lower bound for the modeled late branch, not an exact partition by image order. A few long explicit reflections can still overlap it. The long-image test estimates aggregate crossover error, not a phase match at every seat. Direction-dependent pressure, the polarity of the two emitting faces and the mixer also preclude using an isolated room Green function as an end-to-end drum calibration.

In the original 5 × 6.5 × 3.2 m room every purely longitudinal mode sees heavy curtains opposite bare brick. The model uses the 125 Hz material band for all these modes, including 26.38 Hz. Each gets **5.02 s** even though the predicted average low-band decay is 0.39 s. The first five sit at 26.38, 52.77, 79.15, 105.54 and 131.92 Hz. A single material substitution on the front wall gives **1.26 s** with drywall, average 0.34 s, while retaining the room dimensions, mic positions and standing-wave normalization. Studio now starts with that wall. **Brick studio** recalls the previous configuration. Saved rooms store the surfaces themselves.

Replayed the same first 20 s of the 23 annotated kit excerpts with solved plates. Compare the ensemble mean of per-track median tail levels at 94–114 ms relative to the peak of the first 25 ms. The last column is mean within-track power fraction from 0 to 35 Hz, using 96,000-sample Welch windows.

| Current render | Tail, all 23 | Tail, seven held out | Below 35 Hz |
| --- | ---: | ---: | ---: |
| Brick studio, modes off | −13.81 dB | −12.09 dB | 0.50% |
| Brick studio, modes on | −9.61 dB | −10.45 dB | 5.47% |
| Studio, modes on | −14.07 dB | −13.54 dB | 1.55% |

The earlier 4.11 dB increase reproduced at 4.20 dB here. A third-order 150 Hz high-pass applied during measurement reduced the gap to 1.70 dB and 220 Hz reduced it to 0.73 dB. The controlled room actually has *less* sustain than the recorded −12.22 dB average. This is a preset decision about excessive bass, without using the unknown mix as a physical target.

**External check.** Used all 130 omnidirectional 96 kHz responses in the [Queen Mary C4DM classroom dataset](https://isophonics.net/content/room-impulse-response-data-set) for analysis only. No audio is included. Downsample to 4 kHz, window 40–500 ms, zero-pad to 0.25 Hz bin spacing and average linear power across the grid. In a nominal 7.5 × 9 × 3.5 m box at 343 m/s the (0,2,0), (1,1,1) and (2,2,1) frequencies are 38.11, 57.33 and 77.10 Hz. Nearby measured peaks are 38.00, 57.75 and 77.25 Hz. The respective 10th–90th percentile spreads across positions are 12.7, 13.4 and 12.3 dB. Several possible orders overlap. This supports checking spatial variability and peak locations, without identifying unique modes or an absolute residue. The 70–140 Hz median band energy at 1.0 and 1.5 s was nearly unchanged, making a full-tail decay fit unreliable. Neither the source spectrum nor the walls represent the modeled Studio.

#### Reciprocal room pressure

Kept the optional first-order mechanical returns. Did not connect the listening field back to the oscillators. In the axial regression, moving the emitter or an omni receiver from the wall to the half-width node drops energy below 10⁻¹⁰ of the wall case. The velocity pickup at that same node retains more than half the wall pressure energy. Feeding a directional microphone sample back would therefore apply force at a pressure null, even before considering sends, solo, bleed or level.

A separate mechanical field would need a source in calibrated volume velocity and a matching pressure-to-generalized-force projection. Integrate the signed chamber basis over both receiving faces in world coordinates. Use that same overlap, transposed with modal mass and area factors, at launch. The present acceleration transient, fitted sensitivities and compact piston approximation do not form that power-conjugate pair. Also, an aggregate coordinate loses emitter identity. Removing self-return would require per-source state or an equivalent subtraction, and a late residual would need to exclude the direct and selected image kernels with a causal transition. A test for this design should bound total stored energy after the last hit, including nearly coincident drum and room resonances, with identical mechanical traces across arbitrary mixer edits. A gain chosen just to prevent runaway would establish none of those properties. No late mechanical feedback or self-return is enabled.

#### Where the time went

Separate diagnostic build, 2,400 × 128 frames per case, original brick room. The table reports rounded percentages of measured stream time in nested timestamp scopes with child intervals removed from their parents. The impact column covers hand and beater contact. Rim closure, wire and cymbal nonlinear work also appears in the rest of the voice. The room column includes diffuse injection, feedback, readout and crossover. The pole column includes low-rate launch, pole rotation and pressure observation. Image time includes the room direct tap in the same bank. The overhead and close column includes history writes and the cost of dispatching child probes. Columns exclude some routing and iterator work.

| Workload | Voice excluding next three | Contact | Bend | Modal step and radiation | Sympathy | Direct mics and history | Spill | Image paths | Room | Poles | Console | Input dispatch |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Groove | 11.6 | 1.8 | 0.4 | 7.9 | 17.8 | 17.4 | 8.9 | 11.5 | 12.0 | 4.4 | 1.8 | 0.1 |
| Adjustment | 9.6 | 2.1 | 0.7 | 7.7 | 19.4 | 20.9 | 10.1 | 10.1 | 10.9 | 4.2 | 0.9 | 0.1 |
| Pedal | 10.7 | 2.3 | 0.8 | 8.0 | 21.7 | 17.5 | 10.5 | 10.4 | 9.5 | 4.3 | 0.9 | 0.3 |
| Detailed + W + R | 9.6 | 2.1 | 0.7 | 7.6 | 30.1 | 15.8 | 9.8 | 14.2 | 4.4 | 1.6 | 0.8 | 0.3 |

These are approximate shares. A short empty scope recorded about 29 counter ticks and the entire wrapper about 98. Subtracting that standalone overhead per call gave impossible negative estimates on some inlined paths, so the table retains probe overhead. Short spill calls are especially sensitive. A separate 7,549-sample hardware cycle profile of uninstrumented Formed and Adjust, including preparation, attributed 20.47% to SIMD pressure reception, 5.50% to spill, 5.45% to image fills and 3.87% to chamber stepping. Both methods identify acoustic coupling as an important partitioning cost.

In the diagnostic pedal run, median thread CPU was 3,826 µs in the 54 all-instrument strike blocks versus 3,179 µs outside the first 512 frames of each cycle. Detailed with reflections gave 3,881 versus 3,269 µs. In Adjust, the 90 blocks rendering a release had a median of 3,646 µs, the 400 update blocks 3,841 µs, and the whole run 3,375 µs. These sets overlap. The largest block sums spent inside mount and release scopes were about 123 and 494 µs respectively, including the old voice inside release. In the pedal test the touch scope peaked near 69 µs. The allocator probe covered 61,440 rendered frames, 480 edits, plate swaps, removal and reinstatement, CC4 and room switching with zero rendering-thread allocations or frees.

The slowest instrumented Detailed block was block 1,517, away from the 45-block all-voice strike grid. Voice stepping, pressure reception, images and room processing were all elevated together. Bend ran twice per continuously active voice in each 128-frame block and accounted for less than 1% overall. There was no unique contact or modal-update spike explaining all outliers. Subnormal arithmetic was not independently counted. No flush-to-zero or fast-math changes were made. Future partitioning should preserve the read-before-write pressure barrier and ordered receiver sums, budget separately for release tails and distribute independent capsule work. No parallel scheduler is included.

#### Final release callback matrix

The release harness ran on logical CPU 14 at 48 kHz using the new Studio. The deadlines for 32, 64, 128 and 256 frames were 667, 1,333, 2,667 and 5,333 µs respectively. Each cell gives elapsed median / p99 / p99.9 / maximum in µs, then missed deadlines. Rows total 307,200 frames each per block size. W enables standing waves, R enables reflected coupling. Formed strikes all 19 instruments together every 120 ms with geometry-derived modes installed on the cymbals. Pedal adds 1 kHz CC4. Spill also opens every bleed send. Room quality rows use the Spill workload. The four-size Groove uses solved plates. The separate analytical Groove, Cymbals and Kit rows have no construction solves. The host was shared and other build or analysis jobs overlapped some rows. The changing background load limits comparisons between cells. Spill and Studio + W use the same settings and produce identical PCM, giving a control for that variation.


| Load | 32 frames | 64 frames | 128 frames | 256 frames |
| --- | ---: | ---: | ---: | ---: |
| Groove | 248 / 636 / 1456 / 2240 · 84 | 512 / 1013 / 1583 / 2077 · 11 | 1028 / 1622 / 2102 / 2120 · 0 | 2102 / 3516 / 4495 / 4716 · 0 |
| Formed | 540 / 1258 / 1622 / 2545 · 472 | 1101 / 2663 / 3552 / 4898 · 263 | 2200 / 3940 / 5622 / 6665 · 156 | 4502 / 10519 / 15203 / 17728 · 133 |
| Pedal | 554 / 1518 / 2565 / 4871 · 606 | 1168 / 3025 / 5025 / 6546 · 1458 | 2714 / 8391 / 18534 / 31059 · 1236 | 4754 / 8761 / 10754 / 11602 · 209 |
| Spill | 524 / 1079 / 1554 / 2481 · 859 | 1034 / 2080 / 3750 / 4847 · 424 | 2098 / 4021 / 5675 / 7310 · 192 | 4070 / 7683 / 10134 / 10487 · 82 |
| Groove (analytical) | — | — | 940 / 1895 / 2550 / 2918 · 2 | — |
| Cymbals | — | — | 1566 / 3328 / 4248 / 5828 · 58 | — |
| Kit | — | — | 2056 / 4219 / 5658 / 6497 · 138 | — |
| Formed (repeat) | — | — | 2117 / 3744 / 5236 / 7899 · 135 | — |
| Adjust | — | — | 2326 / 4974 / 8704 / 9855 · 854 | — |
| Direct | 421 / 977 / 2135 / 3103 · 432 | 841 / 1801 / 2722 / 2994 · 415 | 1589 / 2593 / 3578 / 4373 · 21 | 3297 / 5340 / 6987 / 7573 · 13 |
| Live + W | 469 / 814 / 1408 / 2327 · 178 | 926 / 1675 / 2645 / 3163 · 132 | 1868 / 2662 / 3489 / 3739 · 23 | 3803 / 5978 / 7274 / 8676 · 21 |
| Studio | 469 / 889 / 1455 / 1729 · 204 | 988 / 1825 / 2953 / 3094 · 177 | 1870 / 3674 / 4938 / 6434 · 85 | 3868 / 7271 / 10067 / 10762 · 45 |
| Studio + W | 504 / 1273 / 2395 / 3124 · 241 | 967 / 1933 / 3185 / 3792 · 175 | 1931 / 2905 / 3482 / 4358 · 52 | 3855 / 6152 / 7645 / 7843 · 24 |
| Studio + W + R | 513 / 864 / 1558 / 2940 · 235 | 1024 / 1502 / 1823 / 2060 · 143 | 2103 / 2770 / 3631 / 4016 · 34 | 4133 / 5940 / 6718 / 6733 · 25 |
| Detailed | 506 / 949 / 1522 / 2337 · 222 | 2011 / 3634 / 6267 / 7220 · 2803 | 4761 / 7905 / 14342 / 15426 · 2386 | 8906 / 27096 / 33590 / 48302 · 1193 |
| Detailed + W | 1108 / 2096 / 3490 / 5163 · 9448 | 2411 / 4306 / 8828 / 14862 · 4780 | 4711 / 11417 / 15868 / 16169 · 2396 | 9044 / 12696 / 23932 / 28301 · 1200 |
| Detailed + W + R | 1345 / 3006 / 6168 / 8042 · 9600 | 2592 / 4886 / 8674 / 10550 · 4800 | 5586 / 9645 / 17630 / 23035 · 2400 | 5862 / 11642 / 15284 / 15329 · 814 |

| 128-frame load | Mean elapsed µs | Peak thread CPU µs | CPU at slowest elapsed block µs | CPU misses | Grid starts in 20 highest CPU blocks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Groove | 1065.1 | 2053.8 | 1979.5 | 0 | — |
| Formed | 2287.6 | 6362.2 | 6362.2 | 142 | 0 |
| Pedal | 3220.0 | 6509.2 | 5742.3 | 1185 | 8 |
| Spill | 2214.9 | 6889.6 | 6889.6 | 171 | 0 |
| Groove (analytical) | 986.5 | 2687.2 | 2687.2 | 1 | — |
| Cymbals | 1651.2 | 5740.1 | 5740.1 | 54 | 1 |
| Kit | 2175.0 | 6100.6 | 5910.9 | 132 | 0 |
| Formed (repeat) | 2209.0 | 7297.1 | 7297.1 | 121 | 1 |
| Adjust | 2541.8 | 8684.3 | 8684.3 | 802 | 2 |
| Direct | 1649.3 | 4351.7 | 4351.7 | 15 | 2 |
| Live + W | 1910.8 | 3697.7 | 3697.7 | 20 | 2 |
| Studio | 1953.1 | 6085.8 | 6085.8 | 76 | 2 |
| Studio + W | 1985.3 | 4292.3 | 4292.3 | 49 | 3 |
| Studio + W + R | 2141.3 | 3937.2 | 3937.2 | 28 | 2 |
| Detailed | 4847.6 | 8349.4 | 5990.5 | 2377 | 8 |
| Detailed + W | 4938.1 | 8924.2 | 7575.8 | 2396 | 8 |
| Detailed + W + R | 5660.6 | 9659.2 | 9590.8 | 2400 | 4 |

**Repeatability.** At 128 frames the slowest Pedal block (119) took 31.06 ms elapsed and 5.74 ms on the rendering thread. Peak thread CPU of 6.51 ms occurred in a different block (1,052). Scheduler delay alone cannot explain the misses. At the same time, comparing raw timings across this run can give the wrong sign for the cost of a feature. For instance, the nominally heavier Spill workload ran faster than Pedal. In an earlier run with the brick wall before the final preparation and spill optimizations, Detailed + W + R had a 2.55 ms median with 557 misses at 128 frames and 1,285 misses at 32 frames. The shared machine’s load changed substantially during the final matrix.

I repeated the first four workloads on CPU 16 and the room sweep on CPU 14. Each used the same 307,200 samples per size. The repeat below reports the 128-frame cases separately so the host variation stays visible.

| Repeat at 128 frames | Median µs | p99 µs | p99.9 µs | Maximum µs | Misses of 2,400 | CPU peak µs | CPU misses |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Groove | 2113 | 3995 | 6461 | 7839 | 89 | 3842 | 49 |
| Formed | 4582 | 12212 | 16278 | 18884 | 2398 | 11768 | 2396 |
| Pedal | 4599 | 11701 | 16854 | 20472 | 2391 | 9662 | 2386 |
| Spill | 2118 | 3577 | 4905 | 6100 | 175 | 6066 | 171 |
| Direct | 1624 | 3566 | 5256 | 5797 | 113 | 5755 | 111 |
| Live + W | 1899 | 4004 | 5230 | 5460 | 307 | 5434 | 303 |
| Studio | 2000 | 3601 | 4167 | 4995 | 166 | 4938 | 166 |
| Studio + W | 2100 | 5718 | 9048 | 9922 | 409 | 9611 | 408 |
| Studio + W + R | 2138 | 5757 | 6707 | 8532 | 279 | 8431 | 259 |
| Detailed | 2137 | 5092 | 7652 | 9241 | 193 | 8818 | 169 |
| Detailed + W | 2173 | 4106 | 8316 | 9522 | 194 | 9288 | 184 |
| Detailed + W + R | 2484 | 4565 | 6021 | 6212 | 381 | 5969 | 355 |

The PCM hashes matched across all 48 repeated workload and block-size combinations. The elapsed medians moved in both directions. For Detailed + W + R at 128 frames, the median went from 5.59 to 2.48 ms, leaving only about 0.18 ms of median headroom on the faster run. Of the 381 elapsed misses on that run, 355 blocks exceeded the deadline on thread CPU time alone. At 32 frames the same run missed 2,409 of 9,600 elapsed deadlines and 1,709 on CPU time. These are stress cases without audio device I/O. They justify budgeting for simultaneous work across the kit even when the median fits. The runs cannot isolate a particular cause for every spike or establish a reliable minimum device buffer.

## Listening pass on the original kit and three extended drums

Compared 7bf12d923 with 0723485b5. I listened to 29 pairs in varied order
before the first edits, then checked recordings against the old and revised
renders. This was an informal ranking of audible differences. Different
recording chains, playing positions, tunings and rooms confound the comparison.
The order below groups articulations of the same instrument together.

- Timpani sounded plucked. A bank of damped kettle air resonances now responds
  to the strike, with the felt and the air displaced by the head contributing
  at different frequencies. The cavity is approximated by a cylinder with the
  configured depth and mouth diameter. Adding a second soft impact dulled the note.
  The revised sound still has a conspicuously pitched start.
- Taiko had a hard knock over the bass. A separate 104 Hz hall example also
  had a strong partial near 220 Hz, so I kept that register and softened the
  contact through the compliance of the hide. The difference is subtle.
- Crash needed more low wash. The hats needed a less brittle closed tick
  and a distinct pedal thump. A stick tap drives the stand while closure also
  drives the air and lower linkage. A single louder stand mode peaked too
  early. Two opposite residues at 61 and 75 Hz let the thump build after
  contact. Those are fitted stand parameters, not measured hardware geometry.
- Snare had too much sustained pitched sound and a long, noisy rim attack.
  Rebalanced the coupled heads, shell and short impact. For rototom, the open
  frame now allows cancellation between the two faces of the fundamental
  while more partials carry the stick sound.
- Ride bow and bell still sound too similar. The cup now excites two bands
  and the bow spreads its energy over more modes. Two alternatives concentrating
  the bell lower gave a clearer initial ping but left a whistle near 2.5 or
  2.3 kHz. Body error rose to 8.0 and 6.1 dB respectively. Neither was kept.
- Floor tom benefited from less fundamental relative to the tip. Kick needed
  less beater click in both buried and released strikes. China and splash
  needed different balances of flange, bow and upper wash. Their attacks
  got closer at some cost to the next 220 ms. The two rack toms already
  sounded relatively close and share the smaller contact adjustments.

### Isolated strikes

Run the ignored `render_drum_comparisons` test with a fresh `DRUM_RENDER_DIR`
on each revision. These numbers use velocity 0.73 (file suffix `-1`), close
solo except overheads for crash, China and splash, with spill and coupling
off. All processing below is for comparison only. The engine uses no samples.

The 150 reference takes include DRSKit kick with and without contact, snare
top and Tom1–3 spots, CrocellKit pedal and rimshot spots and left overhead
for China and splash, and Virtuosity Drums overheads at layers 2–3 for the
other cymbal articulations. The other references were VCSL Timpani1D layers
3 and 5 with both repeats, SCC Taiko Drums hits 2-6, 1-19, 1-25, 2-5 and
2-4, and the vintage Remo Roto3Stick P, F and FF previews. Additional
listening included Royotoms A3, the hall taiko and alternate kit microphones.

For mono 24 kHz audio, align to the first 9% crossing of the initial 180 ms
peak using a 45 Hz second-order high-pass for detection only. In each window
sum squared FFT magnitudes in five bands bounded by 0, 160, 550, 2000, 5000
and 11000 Hz. Express each as dB relative to their sum. Envelope compares
three energy ratios in dB, 0–5 to 5–45 ms, 80–240 to 0–80 ms and 282–632 to
0–80 ms. Each entry is the mean absolute difference from the per-feature
reference medians, in dB, **previous → revised**. Low-energy bands get equal
weight. The onset detector and room noise floor can move the envelope error
substantially. This measures calibration against these examples, not listener
preference or performance on an independent test set.

| Instrument | Takes | Attack 0–102 ms | Body 102–322 ms | Envelope |
|---|---:|---:|---:|---:|
| Timpani | 4 | 6.2 → 3.6 | 4.5 → 3.6 | 3.6 → 4.6 |
| Taiko | 5 | 1.9 → 1.3 | 6.9 → 6.4 | 4.0 → 4.0 |
| Crash | 8 | 4.3 → 2.1 | 4.5 → 3.6 | 3.1 → 3.2 |
| Closed hat | 8 | 6.5 → 5.1 | 9.9 → 9.0 | 12.8 → 10.9 |
| Open hat | 6 | 2.6 → 2.3 | 4.3 → 3.0 | 1.4 → 2.2 |
| Pedal chick | 5 | 8.2 → 4.2 | 12.3 → 8.6 | 8.1 → 8.6 |
| Snare | 17 | 4.1 → 3.7 | 4.2 → 2.3 | 3.7 → 2.1 |
| Rimshot | 6 | 6.8 → 5.1 | 4.5 → 4.5 | 6.2 → 8.0 |
| Rototom | 3 | 8.7 → 6.1 | 2.5 → 3.5 | 2.9 → 1.8 |
| Ride bow | 8 | 3.2 → 3.6 | 4.2 → 3.8 | 0.4 → 1.4 |
| Ride bell | 6 | 3.7 → 3.7 | 3.0 → 2.5 | 1.4 → 2.6 |
| Floor tom | 10 | 2.7 → 2.5 | 0.6 → 1.5 | 4.0 → 2.1 |
| Kick buried | 16 | 6.5 → 4.2 | 8.6 → 8.4 | 3.3 → 3.2 |
| Kick released | 17 | 5.9 → 4.1 | 3.6 → 3.6 | 2.9 → 2.8 |
| China | 6 | 4.0 → 3.3 | 3.3 → 4.0 | 2.5 → 2.8 |
| Splash | 6 | 2.6 → 2.1 | 1.6 → 3.2 | 2.2 → 1.6 |
| Rack tom 2 | 10 | 2.3 → 1.6 | 0.7 → 0.7 | 4.7 → 4.7 |
| Rack tom 1 | 9 | 1.8 → 1.4 | 1.3 → 1.4 | 1.7 → 1.6 |
| Equal weight per row | 150 | **4.56 → 3.33** | **4.48 → 4.09** | **3.82 → 3.78** |

### Kit context

Replayed the first ten seconds of three MDB Drums MusicDelta performances
at 48 kHz with solved cymbals, the same events and deterministic velocity
and position estimates on both revisions. Compared mono drum stems using
relative band power (30, 100, 320, 850, 2100, 5500 and 12000 Hz boundaries)
and correlation of 10 ms log energies.

| Track | Kit index | Mean band error in dB | Envelope correlation |
|---|---:|---:|---:|
| Rock | 6 | 1.870 → 1.796 | 0.742 → 0.735 |
| SwingJazz | 5 | 2.277 → 2.096 | 0.710 → 0.712 |
| 80sRock | 9 | 3.291 → 2.748 | 0.773 → 0.773 |

The spectral balance moved closer on all three, with little change in envelope
correlation. The recorded backbeat has more body and a less uniform decay.
The pedal chick is still bright, and the model does not capture all the
variation in repeated cymbal strokes. In particular, stronger low stand
motion does not reproduce the way a real pair of rims closes. These are
better targets for further work than matching a particular room tail.

## Solved cymbal listening pass

The earlier isolated WAVs used the analytical plates. The eight groove
checks below and the new isolated comparison both use geometry-derived
cymbals. For isolated checks, run the ignored `render_drum_comparisons` test
with `DRUM_RENDER_SOLVED=1` and a fresh `DRUM_RENDER_DIR`. Leave the former
unset for the analytical comparison. Both runs now include hat and bell
repetitions. Each construction is solved once for all three velocities.

Compared fd8cacad8 to 5eda29bce. The previous revision used a local test
harness with the same comparison setup and construction request. Both sides
used the preview blank for each instrument. With velocity 0.73, the same
windows and reference medians as above gave the following errors in dB.

| Solved plate | Attack | Body | Envelope |
|---|---:|---:|---:|
| Ride bell | 2.25 → 2.19 | 2.78 → 2.53 | 3.50 → 1.83 |
| Ride bow | 3.92 → 3.40 | 4.38 → 3.92 | 1.41 → 0.90 |
| Closed hat | 4.54 → 1.30 | 6.03 → 3.76 | 11.10 → 10.07 |
| Open hat | 2.91 → 2.55 | 3.35 → 3.29 | 3.24 → 2.75 |
| Pedal chick | 4.49 → 2.56 | 7.84 → 5.52 | 10.24 → 9.15 |

The difference between bell and bow band levels missed the corresponding
Virtuosity difference by 4.23 → 3.60 dB across the ten attack and body
bands. The solved bell now puts less energy into the diffuse tap, with
a broad response through the projected modes. Stronger emphasis on a
single narrow group left a whistle. The bell still has a conspicuously
regular decay. Applying the same correction to the analytical bell made
it worse and was dropped.

The hats had a hollow knock around 600–750 Hz. The coherent band now
narrows under pressure, the upper plate loads a short clutch resonance,
and closure drives a separate, slower squeeze pulse. On the solved closed
hat an early trial lost 6.8 dB of integrated level at velocity 0.73.
Restoring the stick contribution brought this within 0.24 dB of the old
level over the first 917 ms. A two-resonance clutch gave a slightly less
pitched tick but increased closed-hat body error to 5.71 dB. The retained
clutch is a fitted lumped response. Its low pitched component is still
audible on fast patterns.

Across velocities 0.4, 0.73 and 1.0 the solved closed-hat attack error
averaged 4.76 → 2.39 dB. The analytical result was 4.82 → 2.62 dB.
For this check each velocity used the median of the first, second and
highest available Virtuosity layers respectively. These are approximate
velocity matches. The same three-layer comparison showed a slight increase
in solved bell body error (3.71 → 3.83 dB). A second comparison to different
microphones was mixed. Against the brighter Crocell ride spot, bow attack
error rose from 6.0 to 6.5 dB, while DRSKit closed-hat body error fell
from 3.1 to 2.0 dB.

On solved cymbals the stick now samples up to 4 mm along the circumference,
then projects back to playable metal. It uses the existing deterministic
noise state. Each hit retains its requested velocity. Across the first
eight 65 ms windows of the closed-hat roll the standard deviation of level
rose from 0.28 to 0.62 dB and mean absolute waveform correlation fell
from 0.36 to 0.22. This checks repeatability and variation, without
establishing how much variation a player would produce.

### Listening in context

Same 10-second protocol and six-band metric as above. The clip order was
shuffled for a second listen to short excerpts. The same listener had
already heard the material, and two of the three clips in each group
shared a performance. It was easy to pick out the recording.

| MDB Drums performance | Mean band error, dB |
|---|---:|
| Shadows | 4.445 → 4.387 |
| FusionJazz | 1.209 → 1.136 |
| ModalJazz | 1.761 → 1.708 |
| Disco | 1.875 → 2.178 |
| FunkJazz | 2.527 → 2.663 |
| LatinJazz | 1.815 → 1.567 |
| Rock | 1.796 → 1.742 |
| SwingJazz | 2.096 → 2.108 |

The closed hat is less cowbell-like, especially on Disco. The open pair
still buzzes on a fixed pitch, the crash has a hollow swell and the
backbeat lacks the room and body of some stems. The band errors in full
grooves were essentially unchanged on average.

The Small hours kick on SwingJazz sounded especially synthetic. For eight
kick events without another kick, SD or HFT event within 146 ms, median
35–160 Hz energy from 180–300 ms relative to 0–120 ms was −31.7 dB
recorded and −10.5 dB rendered. Replacing just the kick with Studio maple
gave −15.4 dB. On Rock the reference was −14.9 dB, Pocket trio gave
−20.9 dB and Arena birch gave −14.5 dB. These are mixed stems with other
instruments still playing. Both kick choice and the direction of the
error varied, so this pass leaves kick decay alone.

### Listening follow-up to f415b0de9

The six targets were a pitched hi-hat tick, hollow crash swell, ride bell
whistle, synthetic kick, dry snare and overly clean toms. The comparison
uses the same recordings and performance estimates as above. These takes
have been heard repeatedly during development. The comparisons are useful
for diagnosing a sound but cannot establish blind listener preference.

Use the isolated-strike procedure above, with DRUM_RENDER_SOLVED=1 for the
geometry bank. For this table taper both the references and renders with a
Tukey window (alpha 0.12) before measuring each spectrum. This reduces the
effect of cutting through a loud bass cycle. Envelope ratios are unchanged
in definition. All entries are absolute errors in dB at velocity 0.73.

| Instrument | Attack | Body | Envelope |
|---|---:|---:|---:|
| Kick, held | 4.03 → 3.34 | 10.67 → 9.93 | 3.16 → 4.04 |
| Kick, released | 4.66 → 3.92 | 8.47 → 8.94 | 2.84 → 3.05 |
| Snare | 3.83 → 3.62 | 2.39 → 2.01 | 2.07 → 2.26 |
| Rack tom | 2.93 → 2.86 | 6.61 → 6.43 | 1.57 → 1.55 |
| Middle tom | 1.66 → 1.63 | 4.19 → 4.39 | 4.66 → 4.65 |
| Floor tom | 2.71 → 2.58 | 2.14 → 2.33 | 2.15 → 2.15 |
| Crash | 1.65 → 1.43 | 3.61 → 3.39 | 2.20 → 1.14 |
| Ride bell | 2.36 → 2.39 | 3.13 → 3.80 | 1.83 → 2.63 |
| Ride bow | 3.17 → 2.70 | 4.61 → 4.57 | 0.90 → 0.56 |
| Hats, closed | 2.00 → 2.39 | 3.94 → 4.87 | 10.07 → 9.23 |
| Hats, open | 3.06 → 2.84 | 3.52 → 3.44 | 2.75 → 2.48 |

#### Ringing and repeated hits

A whistle can move within a band without appreciably changing band level.
For each 510–950 ms Hann-windowed decay, slide a 15 Hz rectangular sum
over a 1 Hz FFT grid and divide its maximum by total 100 Hz–11 kHz energy.
Values closer to zero indicate a more concentrated note. Compare the
strongest window in each take, irrespective of pitch.

| Decay | Reference median | Geometry bank | Analytical bank |
|---|---:|---:|---:|
| Ride bell | −8.0 | −2.2 → −6.7 | −6.5 → −8.7 |
| Ride bow | −9.3 | −5.1 → −4.7 | −8.7 → −10.0 |
| Open hats | −10.2 | −3.0 → −6.2 | −9.8 → −9.8 |
| Crash | −13.4 | −10.3 → −11.5 | −10.6 → −11.7 |

The bell now excites a band above the main cup resonance instead of
reinforcing its lower shoulder. The solved bell sounds less like a single
sine wave. Its strongest window drops from 60% to 21% of the decay, against
16% recorded. Some low ringing remains on the bow. A further band of loss
improved bow concentration by just 0.2 dB while the bell moved away from
the recording. That extra correction was dropped. Solid crashes let short
waves build sooner than long ones, based on the square root of the ratio
of band centers. Large vents reduce this contrast. This is an envelope
approximation to dispersion. The hollow swell is less conspicuous but the
reference still has more low body.

With both hats free, easing the middle-band sustain boost made the solved
tail less pitched. Applying the same loss to the analytical bank moved
concentration from −9.8 to −8.0 dB, so it keeps its earlier gap law. For
closed hats the two clutch resonances share the stick impulse. Neither
responds to a pedal-only strike. The second follows mounting tension.
Across 46 Disco closed-hat events the conspicuous 236 Hz peak fell by
about 5 dB. Mean absolute waveform correlation over the first eight 65 ms
roll attacks fell from 0.22 to 0.13. The cost is a less accurate low band
against Virtuosity. Across the three velocity layers solved closed-hat
body error grew from 4.62 to 5.59 dB. Open-hat body error fell from 3.93
to 3.77 dB. The tick is still brighter and more regular than the stem.

#### Moving heads and contact

The kick now uses the two tap pitches and the cavity coupling to resolve
two diametric modes, replacing a batter mode and two extra tones. Both
dipoles cancel at the center. Liner and felt loss follow each film's
participation. A bounded rotation of mass-normalized velocities exchanges
energy between the two lowest concentric modes. The amount depends on
displacement and whether a beater actually bears against the head.
This preserves kinetic energy in the exchange step. Its strength and
the radiation weights are fitted. A stronger free-stroke transfer made
the jazz kick sound more pitched and was rejected. For the held kick,
95–320 Hz energy relative to full-band energy at 100–240 ms rose from
−20.2 to −12.7 dB against −7.1 dB recorded (Hann window). The released
kick moved from −11.1 to −7.8 dB against −8.2 dB.

Sharing shell energy between nearby partials reduces the clean ringing
on the smaller toms. Over 30–130 ms the strongest 50 Hz slice of the
1.5–9 kHz band changed from −7.5 to −8.4 dB and −7.0 to −7.5 dB, against
−8.2 and −7.4 dB. The floor tom went too far (−9.5 to −11.4 against −9).
The snare change includes both shell and wire returns. Brush taps have a
quieter, roughness-dependent bristle release lasting about 23 ms per
e-fold. Over 0–30 ms the 4–8.5 kHz share moved from −15.5 to −16.6 dB
against −17.7 for Big Rusty layers 4–8. At 30–60 ms this band remains
about 10 dB too strong relative to total attack power. A second coherent
force peak made the brush attack even brighter. It was rejected. The
snare still has a harder crack than the deeper recorded drum.

#### Kit interactions

Across the eight 10-second MDB performances above, mean six-band error
was 2.19 → 2.08 dB and mean log-envelope correlation 0.752 → 0.757.
LatinJazz improved from 1.57 to 1.04 dB, but FusionJazz worsened from
1.14 to 1.38 and Rock from 1.74 to 1.93. This is a modest change overall.

The SwingJazz kick-window ratio above moved from −10.5 to −11.7 dB.
The direct source sum peaks at 73 Hz, but the mix has a competing peak
near 106 Hz. In separate trials disabling standing modes, disabling
mechanical coupling, or moving the 104 Hz floor tom to 90 Hz each left
73 Hz dominant. Felt on both heads brought the source ratio to −14.8 dB
but only −12.5 dB in the mix. The real stem has a much lower note near
55 Hz. The factory kit keeps its open tuning. A blanket decay reduction
would also move the already short Pocket trio kick away from Rock.

#### Ride returns under a moving plate

Compared with 322acf2f3, the solved ride routes part of the actual contact
impulse through the four short-wave paths, including on the cup. Two
dispersive sections and opposite rotations of the returning wave pairs
let motion in the resolved bank redistribute those waves. The rotations
preserve squared amplitude. Their angle, dispersion, radiation and split
between resolved modes, scatter and noise are listening fits. This is a
reduced model of moving boundaries. It does not solve for traveling waves
on the deformed plate. Fixed mixing left a stationary whistle. Modulating
from the short waves themselves produced a conspicuous buzz.

For a medium strike at 850–1630 ms, the following compares the earlier
engine, revised engine and median Virtuosity overhead recording (middle
layers). Band count is inverse concentration of normalized power over
200–8000 Hz in 50 ms Hann frames, 10 ms hop at 24 kHz. Similarity is the
mean cosine of magnitude spectra 60 ms apart. Repetition is the largest
absolute waveform autocorrelation at lags of 5–117 ms relative to lag zero.

| Stroke | Effective bands | Similarity (%) | Repetition (%) |
| --- | --- | --- | --- |
| Bow | 7 / 37 / 38 | 99 / 89 / 84 | 74 / 33 / 27 |
| Bell | 9 / 39 / 30 | 96 / 90 / 88 | 72 / 35 / 35 |

Across three strengths, five-band error at 102–322 ms fell from 4.52
to 2.39 dB on the bow and 4.02 to 3.60 dB on the bell. At 0–102 ms
the bow improved from 3.46 to 3.13 dB, but the bell worsened from
3.44 to 4.10. The separate Crocell ride and bell at medium strength
showed 7.2 → 5.9 and 6.7 → 3.3 dB body error. Shuffled listening still
exposes the difference in tip sound and the bell's grain. These
comparisons use different instruments and recording setups. They do
not establish perceptual equivalence.

#### Free upper hi-hat

The separation of the solved cymbals now controls how much common plate
motion redirects the upper plate returns. The open rim loses less energy
per pass. A distinct, short stick component takes a larger share on light
taps. Low-frequency radiation tapers below the bow band on separation.
These weights are fitted to the acoustic recordings. The analytical
pair keeps its original response. Stronger high-frequency loss in the
returns improved average band balance but exposed a ringing note again.
Adding a coherent pulse to the clamped pair sounded like a wood block
and increased the separate Crocell attack error from 2.5 to 4.9 dB.
Neither variant was retained.

The free pair's late band count rose from 7 to 24 against 32 recorded.
Similarity went from 95 to 87% against 87%, and repetition from 67 to 36%
against 34%. Three-strength attack and body errors fell from 2.60 to 1.71
and 3.77 to 2.96 dB. Mean error in three energy ratios rose from 2.23
to 2.52 dB. Late treble still lasts too long. The reference also has a
more distinct pitched attack.

With both ride and hat changes, byte comparisons of the 126 analytical
WAVs were identical. The solved renders changed only for the ride family
and partly or fully open hats. The closed roll and pedal chick matched.
The eight MDB grooves against 322acf2f3 showed little overall movement
(2.08 → 2.09 dB mean six-band error). FusionJazz improved from 1.38
to 1.27, LatinJazz moved from 1.04 to 1.16. The improvement is easiest
to hear on exposed ride notes.

#### Wire bed and brush taps

On the medium brush tap, disabling just the fan texture moved the 30–60 ms
top-mic 4–8.5 kHz band by 0.3 dB. Silencing wire radiation while retaining
reaction on the head moved it by 13.7 dB. Increasing mechanical resistance
under the fan instead killed the low note. That variant was rejected.

The bed now radiates less sustained diffuse noise for each compression
burst. Wire motion, reaction and decay coefficients are unchanged. The
bottom mic previously treated each half of the bed as a broad source.
After the reduction, the existing near-mic test heard only 2.28 times
as much power over the wires as over bare film. The placement calculation
now averages inverse-square power over individual strand offsets with a
nominal 1 cm capsule patch. This restored the greater than 3:1 contrast
in the original test. The calculation still assumes uniform excitation
along each strand. It happens at mic setup, outside the sample loop.

For each mic, compare 1.5–4 and 4–8.5 kHz mean-square levels over 0–30,
30–60, 60–100 and 100–180 ms, in dB relative to the same mic's broadband
first 30 ms. Use fourth-order Butterworth bandpasses at 24 kHz, with
18 ms of preceding signal for filter startup. Compare the three simulated
strengths to corresponding thirds of the numbered takes (median per
group). These are approximate matches in dynamics. On stick hits the
three libraries receive equal weight.

| Mean absolute error (dB) | Top before | Top after | Bottom before | Bottom after |
| --- | ---: | ---: | ---: | ---: |
| Stick, DRSKit, CrocellKit and Big Rusty | 5.90 | 4.07 | 7.98 | 4.69 |
| Brush, Big Rusty | 4.71 | 2.75 | 7.63 | 4.58 |

The closest isolated match made the ensemble sound too dry. The retained
balance leaves more initial compression noise. Compared with 322acf2f3
including the cymbal changes, mean MDB six-band error increased from
2.08 to 2.44 dB and envelope correlation fell from 0.757 to 0.749.
Shadows and FusionJazz improved, while the other six grooves lost
brightness, particularly SwingJazz. The acoustic calibration favors
the paired raw mics. The mix still needs work.

In a separate informal listening check, the model identified the recording
in 10 of 17 shuffled pairs. Both kick articulations and all three toms
were misidentified. The ride, hats, snare, timpani, taiko and rototom
remained recognizable. This was one short excerpt per articulation, with
familiar libraries and differing tunings, spaces and mic placements.
It cannot establish indistinguishability or predict listener preferences.

### Rototom attack and overtone balance

The earlier Roto3Stick comparison used a 10-inch drum. For this pass I used
the six dry Royotoms A3 strikes (214 Hz body) against the 221 Hz open frame
and the three 8-inch Roto2Stick previews against the 287 Hz twin-ply setting.
The Royotoms head and mic are unknown. The two sets sounded quite different
even at similar levels. Giving both a long dipole obscured that difference.

Medians over recordings and over three rendered velocities (0.40, 0.73, 1).
Aligned to the first 9% crossing after 45 Hz high pass. The analysis uses
the original signal in mono at 24 kHz. Band levels use a Hann window over
the first 40 ms and are relative to total power. The second peak is relative
to the strongest line at 140–390 ms, with 25 Hz minimum peak spacing.

| Head and metric | Recording | f23afb3db | Revised |
| --- | ---: | ---: | ---: |
| Open, 1.5–4.5 kHz | −18.6 dB | −31.7 | −20.9 |
| Open, second peak | −37.3 dB | −15.2 | −32.0 |
| Twin, 500–1500 Hz | −17.8 dB | −8.5 | −15.7 |
| Twin, 4.5–12 kHz | −59.3 dB | −31.2 | −51.9 |
| Twin, strongest line at 400–860 ms | 462 Hz | 480 | 469 |

The free frame uses half the baffled air load estimate. The short tip band
shares the kit's contact filter with separate state from dipole radiation.
Overtone losses, relative tip level and the twin-ply dipole are empirical.
The revised open frame is still about 7 dB light at 500–1500 Hz. I could
still identify the recordings in all six shuffled pairs on familiar
material. The twin-ply render peaks in the first 3 ms while the recorded
attack builds over about 10 ms. These are improvements to particular
aspects of the sound, with a remaining audible onset difference.

### Taiko dynamics

I compared the simulated 19-inch nagado at 103 Hz with the four 95624 hall
strikes and a second SCC selection (Taiko Drum Hit 2-6, 1-19, 1-25, 2-5 and
2-4). Several SCC hits have strong shared low frequencies around 48 and
67 Hz. Substantially reinforcing the lowest partial improved their match
but made the drum too dull in the pitch-matched comparison. Adding another
bank of cavity resonances produced a hollow vowel sound. I discarded both.

At 140–390 ms, the power ratio of 195–240 Hz to 85–120 Hz was −8.1 and
−10.6 dB in the two loud hall strikes, −0.2 dB at medium strength and
+4.8 dB in the quiet hit. At strengths 1, 0.73 and 0.40 the previous
simulation gave −2.0, −2.5 and −3.3 dB. With stretch-dependent drag and
a resonant stick band it gave −11.1, −7.2 and −3.9 dB in the trial.
The trend now agrees, though the quiet stroke still lacks upper motion.
The loss rates are fitted to this contrast, with no attempt to attribute
all differences to hide properties. Grip, position and room are unknown.

For a broader check, use the alignment and spectra above in four windows
(0–40, 40–140, 140–390 and 400–860 ms), six bands split at 130, 240,
500, 1500 and 4500 Hz, and window RMS relative to the first window.
Average the absolute dB differences between group medians over those
28 values. Hall error fell from 2.77 to 2.13 dB, SCC from 4.48 to 4.29.
Both selections informed the fit. The recordings have much more room
sound than the close channel in these renders.

### Timpani attack and pitch

I used the 26-inch drum at 142 Hz, soft felt, radius 0.66, three strengths
and the same close-channel analysis as the taiko. VCSL Timpani6E has a
strong line near the played pitch. I also checked three neighboring
sample groups. The sample labels are identifiers here. A single strong
partial is insufficient to establish the tuning. For each of v2, v3, v5,
average two main-mic round robins in dB and compare to the corresponding
render at 0.40, 0.73, 1. The table reports mean absolute differences over
the three sets of 28 values. These are calibration comparisons, with no
assumption of identical microphones, velocity curves, tuning or room.
Weak upper bands can be dominated by recording noise.

| VCSL group | f23afb3db | Revised |
| --- | ---: | ---: |
| 6E | 9.0 dB | 5.4 dB |
| 6F | 9.0 dB | 7.4 dB |
| 6D | 8.3 dB | 6.4 dB |
| 6G | 9.8 dB | 8.5 dB |

At increasing strengths, 500–1500 Hz contributed −13.8, −12.8 and
−8.9 dB relative to the first 40 ms total, now −24.0, −14.4 and −4.7 dB.
The stronger contrast comes from velocity-dependent transfer to the bowl
and tip band, approximating the stiffening of compressed felt. The gains,
powers and modal weights are fitted. The main note no longer competes
with as much of the short in-phase copy or sustained fifth.

Applying phase diffusion to the entire signal blurred the head pitch.
Only short contact and bowl pressure go through the four all-pass delays,
fixed at 89, 119, 157 and 211 samples for a nominal 26-inch kettle. They
continue across overlapping hits. This approximates unresolved scattering,
with no extra room return or feedback into the head. Tests check impulse
energy and clearing on rest. Soft strokes sound rounder and the accented
strike is more distinct, but the recorded attack spreads out more and
the model still locks onto a steady pitch too quickly.

### Returning waves on edge strikes

The unperforated splash and China previously excited all four upper
bands with the same noise sample. The crash recirculated the low
bands into the high ones even after the fast envelope disappeared.
All three solid plates now use the existing four-path network. Split
the pressure envelope equally in log amplitude before and after the
network. Slow motion from the common plate signal redirects the
returns by an orthogonal rotation, independent of microphone choice.
The flange reduces the coherent return. The crossover, dispersion,
motion sensitivity and band parameters are broadband fits. Drilled
analytical models retain their direct path. Solved openings change
path length, damping and dispersion within the same network.

A trial with feedback near 0.99 left a bell-like note. One 15 Hz
window held nearly all of the splash's late 950–1800 Hz band. A separate
pulse into the return paths failed to consistently improve the first
118 ms. Neither change is retained. The tests cover motion, exhausted
high bands, vented paths, reset and continuity of the prepared bank.

Compare overheads from the solved render test against the archived
Paiste edge strikes (16–20 inch crashes and Chinas, 8–10 inch splashes)
and the isolated kit recordings above. The existing product split
contains 12/4 crash, 12/3 splash and 18/5 China development/test
recordings. Test scores were inspected during development. These
results are diagnostic. Hardware, placement and processing differ.

Use the 24 kHz alignment above. Measure 0–42, 42–160, 160–345,
350–600, 680–1030 and 1150–1580 ms. Envelope is window RMS relative
to 42–160 ms. Band power uses Hann windows, 1 Hz FFT spacing and band
limits 100, 950, 1800, 3000, 4700, 6800 and 11300 Hz, relative to
0–11300 Hz. Concentration uses the strongest 15 Hz per band relative
to that band's power. Take medians across three velocities or across
takes, then mean absolute dB differences. Baseline is 403c9c8eb.

| Source | Envelope | Band power | Concentration |
|---|---:|---:|---:|
| Crash, product test | 1.79 → 0.48 | 5.23 → 4.64 | 1.50 → 2.20 |
| Crash, kit | 1.77 → 2.63 | 2.47 → 2.52 | 1.49 → 1.33 |
| Splash, product test | 2.00 → 1.83 | 4.28 → 2.24 | 2.23 → 1.45 |
| Splash, kit | 2.91 → 3.08 | 4.46 → 2.48 | 1.72 → 1.87 |
| China, product test | 2.62 → 1.12 | 3.81 → 2.38 | 1.77 → 1.46 |
| China, kit | 2.11 → 1.90 | 4.64 → 2.68 | 1.59 → 1.35 |

The crash was closer to the product demos but faded faster than the
Virtuosity recording. In the first ten seconds of MusicDelta Punk
(23 crash events), six-band error fell from 2.49 to 1.84 dB and 10 ms
envelope correlation rose from 0.60 to 0.63. Among five other excerpts
with two or three crash events each, band error changes ranged from
−0.13 to +0.28 dB. In nine randomized pairs with three product demos
per family I could still pick the recording every time. The simulated
tone varied very little with stroke strength, particularly on splash.

### Edge dynamics

Compared quiet through loud strikes separately. The original splash
sent almost the same fraction of its energy into the upper spray at
every velocity. CrocellKit's gentlest splash has a much more audible
low note. The fastest waves now take a larger share of the impact as
the stroke gets harder. The input is relative stick kinetic energy
with an empirical thickness correction, plus a small allowance for
the existing slow wash. This is a proxy for nonlinear transfer, not a
measured conversion efficiency. It changes the unresolved drive of
the new contact only. Crash recordings have a shallower transition.
Splash and China now use the same contact patch variation as crash.

For each strike use the first four windows, six relative bands and
relative RMS from the preceding comparison. Compare renders at 0.40,
0.73 and 1 to medians within three strength groups. For Virtuosity
use the three overhead velocity layers with four repeats per layer.
For CrocellKit sort by sample index and split as evenly as possible
with the extra samples in the earlier groups, using OHCenter (file
channel 8). For a second check use SplashR and ChinaR, and the five
Big Rusty crash overhead layers split 2/2/1. These are different
instruments and approximate velocity matches. No gain matching across
different recordings is implied by the relative dB metrics.

| Mean absolute difference, dB | 403c9c8eb | Returning waves | With dynamics |
|---|---:|---:|---:|
| Virtuosity crash | 2.87 | 3.22 | 3.02 |
| CrocellKit SplashL | 4.60 | 4.06 | 2.33 |
| CrocellKit ChinaL | 4.46 | 3.61 | 2.66 |
| Big Rusty crash | 4.01 | 3.60 | 3.49 |
| CrocellKit SplashR | 3.80 | 4.11 | 3.63 |
| CrocellKit ChinaR | 7.00 | 6.51 | 5.49 |

The largest improvement was in soft strokes. For SplashL, the mean
error in the loud-minus-soft change fell from 6.45 to 2.82 dB with
the new drive. For ChinaL it fell from 4.90 to 2.67 dB. Stronger
low radiation worsened the earlier pooled product-test band error on
splash from 2.24 to 2.91 dB. I retained the change for its better
dynamic contrast. The more resonant ChinaR still has considerably more
movement in the lower register than the simulation. I could identify
all nine kit recordings in shuffled pairs, one per velocity group.
These were familiar instruments with different tuning, rooms and mic
positions, so this is neither a blind human preference test nor
evidence of perceptual equivalence.

#### Moving partials on solved cymbals

I could still pick out a fixed whistle under the splash and open hat.
Compare the same 126 solved renders as 0f019c4e1. Fold to mono at
24 kHz and start at the first 9% crossing of the attack peak. Use
72 ms Hann windows, 10 ms hops and an 8192-point FFT. At local peaks
in the geometric mean power of three frames, measure the wrapped
change in phase advance between hops. Count the share of peak power
with less than 1 Hz change in apparent frequency. Interference,
room returns and noise can all lower this number. It measures how
stationary a partial sounds, not how much the metal changes pitch.

Mean stationary share in 230–1250 Hz for hops 21–71, then median
across the same three render strengths or the recorded takes

| Stroke | Earlier | Angular exchange | Kit recording |
|---|---:|---:|---:|
| Splash | 86% | 37% | 35% |
| Open hat | 66% | 30% | 42% |
| Ride bow | 58% | 43% | 38% |
| Ride bell | 62% | 60% | 58% |
| Crash | 34% | 33% | 34% |
| China | 43% | 40% | 44% |

The splash product recordings gave 40%. In the same low band, the
normalized spectrum of the simulated splash changed by 35% over
60 ms after hop 21, up from 14% (half the L1 distance, averaged to
1.5 s). The catalogue median was 38% and CrocellKit SplashL 44%.
Using the previous three-strength comparison, crash error fell from
3.02 to 2.71 dB, ChinaL from 2.66 to 2.63, while SplashL rose from
2.33 to 2.39. The reserved product splash band error also rose from
2.91 to 3.16 dB. The ride bell still has a conspicuous middle partial.

Exchanging velocities across adjacent frequencies made the China
less convincing. Direct phase perturbations moved displacement at
the control tick. Instead, rotate velocity between the equal-mass
orientations of each solved family every eight samples. A bounded
deterministic fluctuation approximates unresolved stresses. Its
strength falls with motion and pedal closure. The crossover and
velocity scale are empirical. This preserves each pair's energy,
leaves displacement continuous and skips axisymmetric modes. It
neither changes the solved frequencies nor adds another sound source.

#### Separating stick spray from open-hat sustain

Muting contributors separately showed that the sustained broadband
drive into the return paths kept replenishing the treble. On a free
solved pair, launch the broadband pulse from short tip contact and
retain a lower-passed drive from the bow. Let the moving upper plate
redirect the returns more gently after separation. The projection
gives more weight to the lower bow and less to the sparse 2 kHz group.
Reducing return losses further produced an audible electric buzz
after the strike, even on variants with a closer initial decay.
I rejected those variants.

Fraction of power in 6.5–11 kHz in dB, 24 kHz mono, Hann windows
referenced to the onset. Medians of isolated recordings and three
render strengths using the default open hat struck at 64% radius.

| Window | Virtuosity overheads | 0f019c4e1 | Both changes |
|---|---:|---:|---:|
| 10–100 ms | −7.9 | −9.0 | −7.9 |
| 320–610 ms | −14.7 | −9.6 | −14.0 |
| 720–1130 ms | −21.3 | −10.5 | −15.5 |
| 1300–1800 ms | −30.3 | −12.1 | −22.0 |

The earlier three-strength attack, body and energy-ratio errors
changed from 1.71, 2.96 and 2.52 to 1.72, 2.65 and 1.60 dB.
The open hat's middle stationary share in the low band is now 35%.
Late treble is still too prominent relative to this recording, even
as the whole instrument fades about 4.6 dB farther than recorded.

In ten-second MDB excerpts (Punk, Reggae, SpeedMetal, FusionJazz,
Shadows and Zeppelin), mean six-band error moved from 2.91 to
2.87 dB. FusionJazz improved from 1.00 to 0.69 dB. No other excerpt
changed by more than 0.07 dB. The changes were clearer on the
individual cymbals. In a shuffled listening check with one pair per
articulation I identified 11 of 16 recordings, including all eight
metal and pedal examples. This used the development hat with nearly
identical coefficients and the release renders for the other pieces.
The comparisons use familiar sounds, differing rooms, microphones
and tunings. They do not establish human discrimination thresholds.

#### Ride bell attack and relative level

The comparison against 0de1561df uses the default solved Studio ride,
12% and 60% radius, with room bleed and coupling off. In alternating
bow and bell hits at the same stick speed the bell almost disappeared.
Matching each sample's overall loudness had concealed this. Bell minus
bow RMS over the first 20 ms after the first 10% peak crossing, in dB:

| Simulated strike | Before | Revised |
|---|---:|---:|
| 0.40 | −5.0 | +1.3 |
| 0.73 | −5.8 | +1.3 |
| 1.00 | −6.4 | +1.0 |

Virtuosity overheads gave roughly +1 and +2 dB in the middle and top
layers. Crocell's ride mic gave about +3 and +7 dB for the middle and
highest thirds of the available samples ordered by layer. The two
articulations have different layer counts. Neither library provides
matched impact speeds. These constrain the balance only loosely.

Isolating components exposed too much stick spray, then a persistent
midrange tone when the returns were attenuated. Boosting the retained
high modes kept too much treble late in the stroke. Instead, select
up to four unused smooth-blank branches between 5.5 and 10.5 kHz at
construction time. Rank by estimated radiation and mean squared
axial motion across four cup radii. Interpolate the response on the
actual contact patch and keep it with the tip during rebounds. The
short-lived response shares the measured contact impulse, with less
rasp and diffuse wash near the cup. Solved ride returns also lose
more treble per traversal. The four bands are a radiation estimate
outside the mechanical feedback loop. They use the mean finish shift,
omit angular detail and have empirically fitted gains and lifetimes.
They do not add mass or new modes to the displayed displacements.

At 24 kHz mono, measure Hann spectra in 10–100, 115–285, 320–610,
720–1130 and 1300–1800 ms windows. Compare the median across the
three strengths with the median in each recording group. Each of the
45 entries has equal weight, including the initial zero reference.
Entries are RMS relative to the first window, power fraction and
peak-to-mean spectral contrast in bands divided at 100, 1300,
3000, 6500 and 11000 Hz. Mean absolute differences in dB:

| Recordings | Bell before / after | Bow before / after |
|---|---:|---:|
| Paiste development, 14 | 2.87 / 1.86 | 3.00 / 2.87 |
| Paiste reserved, 4 | 2.34 / 1.92 | 3.11 / 3.31 |
| Virtuosity overheads, 6 bell and 8 bow | 2.46 / 2.85 | 1.76 / 1.37 |
| Crocell ride mic, 7 bell and 10 bow | 4.42 / 3.69 | 4.52 / 4.40 |

The reserved summaries were consulted during development. These are
comparisons across products and mic positions, not a blind test. The
bell is much easier to hear over a backbeat. Its first 200 ms became
more concentrated than most references (12 effective bands versus
18–38) and the middle of the decay still spreads too widely. Across
the same six MDB excerpts, FusionJazz and Shadows envelope correlation
each gained 0.005 while six-band error worsened by 0.004 and 0.058 dB.
The other four were unchanged. Of 126 solved comparison WAVs, only
the five ride articulations changed.

#### Bow contact on the same ride

The bow sounded like a click over a splash when the same stroke was
repeated. Isolating the tip, rasp, solved modes and each drive into
the returns showed that simply cutting the broadband components made
the tail whistle. Sample the four short-wave branches across the bow
as well as the bell, with separate radial weights. A flat ride uses
the bow for selection. The bow sends less of each new contact into
rasp and returning waves. The existing oscillators keep ringing
through changes of stroke. Longer-lived extra partials produced
too much persistent treble.

Compared with e1c6f391f, the bow errors above moved from 2.87 to
2.54 dB, 3.31 to 2.91, 1.37 to 1.54 and 4.40 to 3.75 respectively.
Effective bands at 0–200 ms fell from 75 to 54, against group medians
of 28–65. The bell and its roll were unchanged. In Shadows, band
error increased from 4.11 to 4.25 dB while envelope correlation
stayed at 0.803. In shuffled pairs I picked the recording in all six
ride examples and nine of fifteen other comparisons. The ride still
has a recognizable, unusually consistent shimmer. Familiarity with
the renders and different recording chains limit this listening check.

#### Snare contact and level dependence

On 057008333 a light stroke had a brighter initial crack relative to
the note than an accent. Separating the head, shell, diffuse attack,
force noise, hoop and wire returns isolated the problem to the first
few milliseconds of bead contact. At velocity 0.73 the force noise alone
put 4–8.5 kHz at −19 dB in the first 5 ms. The wires were at −46 dB.
Filtering the entire tip darkened the following 5–30 ms too much,
particularly with the strainer off.

Give the unresolved short waves of the film a local compliance in
series with the stick. The effective Hertz coefficient is a fit to
tension and squared incident speed. It stays fixed through rebounds.
This approximates local stretching without solving a second membrane.
The brief noise at compression now follows squared bounded contact
force. The longer texture grows faster on accents. Less of that
texture reaches the underside directly. The brush and hoop retain
their own noise paths.

For each of DRSKit (29), CrocellKit (98) and Big Rusty (40), split
the center recordings into thirds by top-mic peak. Compare group
medians against Studio at radius 0.30 and velocities 0.40, 0.73 and
1.00. Use the first crossing of 9% of the 45 Hz high-passed peak
in the first 85 ms. Resample to 24 kHz and run fourth-order causal
Butterworth bands with 18 ms of lead-in. Express mean square in
1.5–4 and 4–8.5 kHz relative to the same mic's broadband first 30 ms.
Average absolute dB error equally over bands, tiers, libraries and
intervals within each column. These groups approximate playing levels,
with unknown stick velocities, microphone responses and tunings.

| Mic | 0–5 ms | 5–15 and 15–30 | 30–60 and 60–100 | 100–180 and 180–300 |
| --- | ---: | ---: | ---: | ---: |
| Top | 10.89 → 4.83 | 4.42 → 3.59 | 2.73 → 2.54 | 7.11 → 7.22 |
| Bottom | 10.11 → 8.09 | 4.89 → 5.08 | 3.50 → 3.54 | 8.23 → 8.22 |

The initial top band above 4 kHz went from −15.4/−15.6/−15.8 to
−29.1/−25.1/−23.1 dB from light to hard. A separate Virtuosity check
by velocity-layer order improved the first 5 ms on center, off-center,
disengaged and buzz strokes. Rimshot error rose from 1.38 to 1.58 dB.
With wires off the 5–30 ms error rose from 1.43 to 3.89 dB.
A further check on 71 Super Sweet Samples across ten archive groups,
excluding side, mallet, finger, crunch and tilt examples, reduced
first-window median-to-median error in all ten. These comparisons use
the same Studio drum throughout. The 126 solved comparison files
changed only for snare strikes, rimshots and presses. Brushes and
cross-sticks matched byte for byte.

There is a cost in context. In the first ten seconds of each of 23 MDB
performances with solved plates, mean six-band error grew from 2.86 to
3.02 dB. Across the first 100 ms of 239 SD events in 20 performances
it grew from 3.44 to 3.66 dB, averaging bands and tracks equally.
Removing the film compliance cut the full-kit error to 2.93 dB but
restored the unusually bright upper mids on gentle taps. Raising shell
and wire returns with reduced compliance also gave 2.93 dB. For
isolated strokes the 0–60 ms overhead at 2.1–11.5 kHz relative to
100–320 Hz moved from −11.1 to −12.6 dB against −15.6 and −14.0
in DRSKit and CrocellKit. At 320–850 Hz it moved from −9.4 to
−9.9 dB against −7.0 and −7.4. This check uses the louder half by
top-mic attack energy and the left or Crocell center overhead.
The quieter crack helps individual hits. The simulated rolls still
sound unusually even and the body and tail remain thin in some mixes.

### Snare ring radiation

The snare skipped the signed area projection used on kick and toms.
Concentric overtones can still displace air at a local microphone
node. Use their opposite area signs, with an estimated inward pressure
scale of −0.65. Above the coupled dipole, keep the displacement
conversion in head radiation and remove the second inverse-frequency
weight. This changes pressure pickup for all snare articulations,
including brushes and cross-sticks. It leaves the motion alone.

In the louder-half check above, 320–850 Hz changed from −9.9 to
−7.9 dB overhead and −7.1 to −7.7 dB close (references −6.4 and
−11.2 close). In the upper half by layer, the strongest contiguous
50 Hz slice as a fraction of this band's Hann-windowed power at
0–60 ms moved from −5.3 to −3.0 dB overhead, against −2.5 and
−2.1 dB. A stronger projection of −1.1 with the old rolloff left an
exposed 426 Hz note at −1.8 dB. Even the retained version concentrates
more power late at 80–160 ms (−2.0 against −3.6 and −2.8 dB).

For a broader check, split both libraries into thirds by layer.
Use the same 9% onset, filtering from onset, with edges at 100,
320, 850, 2100 and 11500 Hz and intervals bounded by 0, 5, 30,
80, 155 and 250 ms. Average absolute error of tier medians equally
over libraries, microphones, bands, levels and intervals, relative to
each microphone's broadband first 30 ms. Error was 3.53 dB before
both changes, 3.06 with film compliance and 2.94 with ring pressure.
Overhead 320–850 Hz error alone increased from 1.81 to 2.13 dB
with the last change, mainly in the tail. MDB snare windows improved
slightly from 3.66 to 3.61 dB and whole passages went from 3.02 to
3.03 dB. The isolated improvement does not resolve the full-kit gap.
Of 126 solved renders only the 27 snare examples changed.

### Rebound texture and grip release

A quiet Studio short press applied 88% of its opening impulse on
the next contact, but the stick-noise envelope reached 11.6 times
its initial amplitude. The opening tap used a speed-squared rule,
then every positive impulse renewed the attack in proportion to
momentum alone. The discrepancy was particularly audible as a
synthetic tearing sound with the wires switched off.

For each returning tip, scale its impulse by forward tip speed to
estimate compression work, plus a small momentum contribution.
This uses stick speed after the contact step, including shaft flex,
without resolving local slip or work done by a moving membrane.
The gains and grip losses are estimates. A tighter grip loses more
energy and a higher drop sustains the medium press longer. If the
grip lifts during contact, let the tip unload under the free-stroke
time limit. All bounces still act on the same moving head.

Using the 10 kHz detector under Press strokes, compare the first
return to the opening peak with wires off. MDLib medians use 48
recordings per group. Studio medians use three strengths at radius
0.30. A weak return may be missed by the acoustic detector.

| Press | Recorded | Before | After | First return, simulated force at 0.73 |
| --- | ---: | ---: | ---: | ---: |
| Short | −2.8 dB | +14.2 | −2.8 | 25.6 ms |
| Medium | −3.2 dB | +12.6 | −3.3 | 41.9 ms |
| Long | −4.2 dB | +10.2 | −3.4 | 54.8 ms |

Also compare the change from ordinary tap to buzz within each
library and wire setting. Use 96 wires-off and 144 wires-on MDLib
strike controls, medians across all levels per group and the same
Studio velocities as above. Use the 9% onset, broadband first 30 ms
reference and 0–300 ms windows from the film study, averaging
absolute dB error equally across windows, press lengths, broadband
and four bands with edges 75, 370, 1500, 4000 and 8500 Hz. Error
fell from 4.63 to 2.59 dB wires off and 3.47 to 2.63 dB wires on.

The raw envelopes still differ. Without subtracting tap levels,
0–300 ms wires-off error went from 4.87 to 4.25 dB and wires-on
error **rose** from 2.91 to 3.94 dB. The separate Virtuosity long
buzz check (12 per wire state, by velocity thirds) likewise went
from 5.20 to 3.80 dB off and 2.74 to 3.45 dB on over 30–300 ms.
The earlier stick noise partly masked a shortage of sustained
wire sound. Its return peaks were implausible even on the bare head.

### Overlapping wire impacts

Smoothing the peak of the summed wire force missed new local
collisions below that peak. Keep peak loading for the occupancy
estimate, accumulate decaying power from positive local contact
changes and sum the short and scattered components in power. The
decay rate for the diffuse amplitude is estimated at 80% of the
peak loss per sample. The batter hears a stronger cavity return.
The wire reaction on the lower head is unchanged. Both microphones
still hear projections of the same impacts.

Twelve trials included linear and power sums, different loss rates
and cavity gains. With linear addition, a stronger cavity path got
the MDLib wires-on buzz error down to 3.31 dB but raised ordinary
top-mic error from 3.26 to 4.08 dB. The retained power sum gives
the following tradeoffs against 7984dd1f3. These are calibration
sets and differences of a few tenths of a dB are weak evidence.

| Mean absolute error, dB | Before | After |
| --- | ---: | ---: |
| MDLib buzzes, wires on, 0–300 ms | 3.94 | 3.63 |
| Virtuosity long buzz, wires on, 30–300 ms | 3.45 | 3.22 |
| Paired stick high bands, top / bottom | 3.26 / 4.80 | 3.55 / 4.40 |
| Paired brush high bands, top / bottom | 2.74 / 4.55 | 2.59 / 3.58 |
| Both stick mics, all bands and broadband, 0–500 ms | 4.23 | 4.05 |
| MDB whole passages / snare windows | 3.03 / 3.61 | 3.05 / 3.65 |

The paired high bands use the four intervals in Wire bed and brush
taps with the causal filters started at onset. The longer check
extends the rebound windows to 300–500 ms and uses velocity thirds.
In the longer check, DRSKit improved from 3.51 to 2.68 dB while
CrocellKit worsened from 4.09 to 4.50. Heavy accents and the
brightness of sustained rolls still vary considerably by library.

I could identify all 15 recordings in shuffled pairs against the
Studio model. These were the three strengths of each stick library,
Big Rusty brush taps and Virtuosity long presses. The same renders
recur, sometimes with very different drum tunings and noise floors.
This informal check is sensitive to familiarity. Changing only the
snare to the Arena construction lowered the top-mic 0–300 ms error
from 2.46 to 2.22 dB for DRSKit and 3.60 to 3.23 for CrocellKit.
Matching the roughly 142 Hz Big Rusty attack by retuning both heads
of the Studio drum made its error worse, from 3.86 to 4.93 dB.

### Repeated snare strokes and the diametric ring

Restarting the synth for every stroke repeats the noise seed. For
Studio that gave 0.86 correlation at 1.5–9.5 kHz from 45–110 ms.
Playing through one engine gave 0.13, within the recorded range of
0.12–0.13. Keep deterministic seeds. The residual repetition comes
mostly from the low ring.

For each of the first five snare constructions, play 24 stick hits
through the Studio top mic at half-second intervals with no bleed
or coupling. Use eight per strength (0.35, 0.65, 0.95) with the same
uniform offsets up to ±0.048 in velocity, ±0.12 in radius around
0.30 and ±0.5 radians in angle. Compare with center strokes from
DRSKit, CrocellKit, Big Rusty and Virtuosity (29, 98, 40 and 36
respectively) split into thirds by layer order. Align at the 9%
onset above. Take every within-tier pair, the maximum positive
cross-correlation over ±3 ms divided by both window norms, then
the median per drum. Band checks use causal fourth-order Butterworth
filters from onset at 24 kHz. The broadband figures below average
the five synth medians. Different aim, room and capture noise can
all reduce similarity. Even changing just the angle range to ±π
brought Studio's previous 110–200 ms result from 0.70 to 0.40.

| Broadband similarity | Recorded range | Before | After |
| --- | ---: | ---: | ---: |
| 0–10 ms | 0.96–0.98 | 0.927 | 0.926 |
| 10–45 ms | 0.64–0.93 | 0.928 | 0.928 |
| 45–110 ms | 0.30–0.56 | 0.706 | 0.666 |
| 110–200 ms | 0.28–0.69 | 0.690 | 0.589 |

The fitted snare dipole gain ignored cancellation between opposing
lobes at long wavelengths. Approximate this by ka / √(1 + (ka)²)
for each of the two coupled frequencies, with a the head radius.
This is a magnitude estimate shared by both faces. It omits near-field
phase and distance dependence. The physical contact coefficients,
resonant frequencies and decay rates stay the same. The low band
alone (95–340 Hz) remains too regular at 110–200 ms, 0.936 against
0.52–0.89. I hear a less prominent pitched knock, particularly on
the open kit. The difference is subtle within the full mixes.

Increasing moving wire mass eightfold dropped Studio's late
broadband correlation to 0.50 but raised 10–45 ms high-band
correlation from 0.18 to 0.46 (recordings 0.13–0.18). A static
wire preload equivalent to 1 mm of parabolic bow raised late
broadband correlation to 0.81. Adding contact loss or sampling
two more angular mode families at each wire also failed to improve
both repetition and energy consistently. None were retained.

Against 2d1239bad, mean absolute six-band error across 23 MDB passages
went from 3.05 to 3.03 dB, and over 239 snare windows from 3.65 to
3.57 dB. Using the earlier five-band check including broadband over
0–300 ms, Virtuosity center strokes went from 2.86 to 2.58 dB,
rimshots from 5.26 to 5.34 and MDLib buzzes from 3.63 to 3.58.
Eight of ten Super Sweet archive-group medians improved. Across
both mics of DRSKit, CrocellKit and Big Rusty, 0–300 ms changed
little (3.61 to 3.59 dB) and 0–500 ms worsened from 4.05 to 4.14.
These are related checks on existing recordings, not independent
blind listening results.

### Tom contact and the pitched click

At 1f695913d, soft rack tom strokes had a distinct pitched tick. Muting
the noise and shell paths in a diagnostic render left it intact. The
rigid bead repeatedly collided with the film. In 24 strokes per tom,
the median number of peaks in the first 10 ms of simulated force was
16, 9 and 6 from high to low, counting prominence above 10% of peak.
With the flexible shaft, local film compliance and contact loss these
fell to 3.5, 4 and 5. The largest 650–4000 Hz force peak relative to DC
in an 8 ms Hann window dropped from −6, −4 and −2 dB to −40, −33 and
−25 dB. These are checks on the model. We have no measured force trace.

The extra 0.07 s/m of Hunt–Crossley loss represents unresolved short
waves. It is a listening and recording fit. Shaft flex alone or a softer
tip without sufficient dissipation left a conspicuous lower tone on
the floor tom. The tip texture now rises more steeply with velocity.
The pressure calculation filters the translating fundamental separately
from the stick's short ring, using the snare's dipole approximation.
Paired toms give the low overtones more weight as the fundamental
cancels. On open shells, reducing the previous boost to the low partials
helped the attack come through. None of these radiation corrections
feeds the filtered motion back into contact.

The first fit boosted the diametric pair as strongly as higher orders.
That made the 131 Hz unison test fail. The ratio of late receiver power
to early source power reached 0.087 at 38% coupling. Keeping more of the
dipole cancellation and projecting the same filtered fundamental at both
faces brought it down to 0.0184, about 53 times the detuned result. The
rear path had subtracted the raw fundamental from a filtered sum, which
also affected snare transmission. The residual tip ring now follows the
same damping setting as the other contact bands. A stronger dependence
of shell excitation on stroke velocity restored the contrast between
soft and hard floor tom strikes.

For the close mic check, render 24 hits per drum at half-second intervals
with bleed and coupling off. Vary radius 0.27 ± 0.12, angle ± 0.5 radians
and speed 0.35, 0.65 and 0.95, each varied by ± 0.048. Compare against 16 velocity layers
per tom in DRSKit and CrocellKit (second floor tom for CrocellKit).
At 24 kHz, align to 9% of the early high-passed peak. Use the first
8 ms with a Hann window and a 2048-point FFT. Measure the strongest
1.5–4 kHz peak against the strongest peak overall. Also measure the
largest share of that band's power within 15 consecutive bins (176 Hz).

| Median across hits, dB | High rack | Low rack | Floor |
| --- | ---: | ---: | ---: |
| DRSKit peak / share | −22.5 / −6.1 | −27.9 / −6.0 | −25.0 / −5.7 |
| CrocellKit peak / share | −29.6 / −6.4 | −25.0 / −6.3 | −27.0 / −6.7 |
| Previous peak / share | −10.3 / −2.5 | −10.9 / −3.3 | −17.6 / −4.8 |
| Revised peak / share | −20.3 / −6.1 | −22.4 / −6.2 | −27.3 / −6.4 |

For a longer check, normalize to broadband power over 0–30 ms. Compare
broadband and four bands split at 75, 370, 1500, 4000 and 8500 Hz in
successive windows bounded by 0, 5, 15, 30, 60, 100, 180, 300 and
500 ms. Average absolute differences between velocity-third medians
with equal weight per drum, window and band. DRSKit improved from
4.29 to 3.82 dB and CrocellKit from 5.25 to 5.15 dB. Soft hits gained
most. Hard strokes still sounded too similar to one another, and the
370–1500 Hz error increased in both comparisons. In the six-drum
ArtOfDrumming run above, the mean absolute error across three spectral
ratios and four decay windows fell from about 4.0 to 3.7 dB. The middle
concert toms still sound comparatively short and hollow.

The full kit check was mixed. Across the first ten seconds of 23 MDB
passages, mean absolute six-band balance error rose from 3.03 to 3.05 dB.
For the 100 ms after 16 tom onsets in three passages it went from 2.81
to 2.98 dB. Changing the contact and quieting the tip without adjusting
radiation had pushed that last error to 5.73 dB. The remaining low end
depends strongly on tuning, especially around the 100 Hz band boundary.
These are calibration comparisons with different instruments, players
and microphones. The isolated attack is the clearest improvement.

With coupling disabled, 108 of 126 release comparison WAVs with solved
plates were byte-identical to 1f695913d. All 18 changes belonged to the
three toms, the two gel positions or the brushed floor tom. This check
does not cover the rear pressure change in a coupled kit.

### Kick pressure and the late bass swell

At d13c919ef the direct overheads converted head velocity to distant
pressure. The wall images and standing waves received velocity instead.
A second discrepancy was the unsigned axial projection. A translating
pair of heads emitted the same polarity on both sides. The distant
field now uses the overhead's existing one-pole conversion once each
for total head motion and the translating component. Only the latter
changes sign across the drum. All outgoing microphone paths, including
spill, use those signals. The direct close capsules, impact texture,
raw monitor and mechanical pressure network still have their own inputs.
The inspector starts at unit emitted pressure for the overheads as for
the room. This supersedes the separate kick filter in the earlier
inspector description. The 1.45 gain and the softer axial projection
for room paths are still empirical. A sealed shell and a vented one
need not have identical dipole patterns.

Use the isolated pedal hits for each of the three ENST players. On
each overhead, take the three loudest strikes by 25–120 Hz energy
in the first 120 ms. Report the median dB of each interval relative
to that window, averaged across the two channels. Use the annotation
times including the propagation delay. For the simulation use three
roughly one-second-spaced strikes around strengths 0.63, 0.76 and
0.89 at radius 0.14. The last column compares 120–320 Hz with
25–120 Hz over the same initial 120 ms.

| Overheads | 0–20 ms | 20–40 | 40–70 | 70–100 | 100–150 | 150–210 | Upper bass |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ENST 1 | −0.2 | −3.8 | 0.2 | 0.5 | −1.0 | −2.4 | 2.0 |
| ENST 2 | 2.3 | 2.4 | −1.1 | −3.6 | −6.2 | −11.3 | 2.8 |
| ENST 3 | 3.5 | 0.5 | −0.2 | −2.5 | −7.7 | −12.1 | 6.3 |
| Studio maple before | −11.2 | −3.3 | 3.3 | 0.8 | −2.7 | −3.9 | −5.9 |
| Filter only translation, unsigned | −4.2 | 1.4 | 3.0 | −3.1 | −4.1 | −7.4 | −0.8 |
| Studio maple revised | −1.2 | 0.8 | 0.0 | 0.5 | −1.4 | −8.0 | 1.5 |

Averaging absolute errors against the median reference over these
seven measurements and Studio maple, Roadhouse, Concert six and Small
hours gave 6.31, 4.05 and 3.65 dB in the three model conditions. The
Roadhouse upper bass is still weak and Small hours rings longer than
all three references. The new kick has a more immediate attack but
less beater definition than the third recording. The model and
reference drums, force and rooms differ.

For the same 23 MDB kit replays as above, the mean absolute six-band
error went from 3.05 to 2.95 dB for 0–10 s and from 3.60 to 3.42 dB
for the following up-to-ten seconds. Leaving direct spill unfiltered
gave 3.09 and 3.64 dB. The 100–320 Hz band still measures high. The
peak-to-RMS error increased from 3.17 to 3.29 dB on the opening
sections. These checks include model and performance mismatches.

### Listening balance after the pressure change

Across three ENST kits the snare was 1.5, 6.6 and 1.3 dB above the
kick in the overhead pair. Here the comparison uses broadband stereo
energy over 120 ms, taking each instrument's median of its three
strongest annotated strokes. Studio maple went from −6.2 to −2.6 dB
using the strongest of three simulated strokes. Force, shell, microphone
and placement differences limit what can be inferred from this gap.

Doubling snare pressure in the listening paths alone made some
backbeats clearer but increased opening-section peak-to-RMS error
from 3.17 to 3.84 dB on MDB with the original kick. A smaller gain
with a compensating fader change and brighter overheads helped the
full mix, but placed too much of the ENST replay in the 320–850 Hz
band. Keep the acoustic snare level. Instead, use the existing Studio
balance controls to lift the overheads and room while rolling off more
bass there. The close kick carries more of the bottom, and the tom
strips pick up less low-frequency spill. This affects new kits and
explicit balance recall. Saved channel settings still load as written.

| Mean absolute six-band difference | d13c919ef | Pressure only | New Studio balance with pressure |
| --- | ---: | ---: | ---: |
| MDB first 10 s | 3.05 | 2.95 | 2.74 dB |
| MDB following section | 3.60 | 3.42 | 3.17 dB |
| ENST wet mix | 2.09 | 1.94 | 1.84 dB |

Use mono folds, fourth-order Butterworth bandpasses at 30, 100, 320,
850, 2100, 5500 and 12000 Hz and mean square relative to broadband.
Average equally across songs and bands. The two MDB sections each
improved on 17 of 23 songs relative to d13c919ef. The 100–320 Hz share
still ran high by 2.51 and 2.88 dB. No MDB replay reached the output
protection knee. On ENST, comparing individual 10 ms band levels
relative to the whole excerpt with a −30 dB floor gave 4.18, 4.17
and 4.21 dB, so the better average balance did little for articulation.

ENST uses the first ten seconds or available duration of drummer 1
tracks 037, 039, 127, 129, 135 and 141, drummer 2 tracks 039, 041,
045 and 047–049 and drummer 3 tracks 056, 058, 062 and 064–066.
Estimate playing strengths from 42 ms of the annotated close channels,
normalized within instrument and track. Open and closed labels stand
in for the actual pedal motion. Solved Studio maple plates were used
with one playing setup across all three players. These comparisons
guided selection and are not blind tests. The closed hat still has a
pitched tap, and several recorded snares spread out longer in the mix.

Eight fresh ten-second renders matched the mixer trial sample for
sample. All 126 isolated release comparisons with solved plates
produced finite nonzero audio. Their waveform correlations against
d13c919ef were at least 0.990. The levels changed by −1.47 to +2.45 dB.

### A pitched tap on closed hats

In isolated solved hits the 1.2–3.2 kHz band at 10–80 ms barely
changed with the resolved body muted. Removing the whole wash took
away about 24 dB. Removing only the returning waves took away about
5 dB and reduced the strongest 100 Hz slice by nearly 7 dB. These
are ablations of interacting signals, so the differences do not add.

At zero aperture the returns had stopped following the plate motion.
Now the load present at the strike steers the existing scattering
rotation, limited by the lightest contact since that strike. Pedal
closure alone cannot restart it. Attenuate long waves in the unresolved
stick spray as the rims touch. The scattering sensitivity and filter
are fitted approximations. Keep the existing moving modes and pedal
impulse. A trial moving the scatter tuning with pedal position risked
resetting delay history during play and was dropped.

Compare eight Virtuosity overhead samples (velocity layers 2 and 3)
and eight DRSKit overhead samples against the three solved closed hits
at radius 0.64, strengths 0.40, 0.73 and 1.00, with coupling and bleed
off. The simulated close pickup and recorded overheads differ. Fold to
mono at 24 kHz, align at 9% of the initial high-passed peak and measure
the loudest contiguous 100 Hz in 1.2–3.2 kHz relative to all power
in each Hann window. Report medians in dB.

| Window | Virtuosity | DRSKit | 9a12db971 | Revised |
| --- | ---: | ---: | ---: | ---: |
| 10–45 ms | −20.5 | −20.4 | −13.8 | −16.9 |
| 45–90 ms | −21.5 | −20.2 | −13.3 | −17.9 |

Include 0–10, 90–170 and 170–280 ms as well. For each window,
compare that peak, the unwindowed mean square relative to the first
10 ms and power shares split at 0, 1.2, 3.2, 5.2, 7.8 and 11.2 kHz.
The mean absolute difference over those measurements and both
reference sets fell from 3.56 to 2.97 dB. The first 10 ms now have
too little 1.2–3.2 kHz energy and the roll still sounds very regular.

In the same full-kit replays, select closed hits with 55 ms clear
before and 100 ms after. At 10–45 ms the median peak went from
−16.7 to −21.5 dB against −24.2 on ENST (94 hits), but overshot on
MDB from −15.7 to −20.9 against −18.0 (187 hits). Overall six-band
error improved from 1.84 to 1.82 dB on ENST and worsened from 2.74
to 2.79 and 3.17 to 3.22 on MDB. The 10 ms band errors fell by
0.03, 0.02 and 0.02 dB respectively. Keep the change for the
less pitched repeated strike. These tiny mix differences cannot
establish a general listening preference.

For scale, resampling whole excerpts in pairs 10,000 times (NumPy
default RNG, seed 5038) gave a central 95% range for the change in
six-band error of −0.048 to +0.026 dB on ENST and +0.009 to +0.090
dB on the MDB openings. These describe sensitivity to the excerpts
in this set. Several feature the same player and room.

All 126 solved release renders were finite and nonzero. All 111
non-hat renders were byte-identical to 9a12db971. The foot still
excites some shared spray, but its level moved less than 0.007 dB.
Half-open and open level changes were below 0.027 dB.

### Snare backbeats and strainer loading

The low note sometimes persists too strongly even when the mixed
snare sounds short. On ENST player 1 tracks 001 and 002, compare
140–280 Hz at 95–125 ms with 10–25 ms. The median on the close
channel is −29.6 dB engaged and −8.5 dB released. On Virtuosity
center hits it is −32.6 and −20.7 dB. The three Studio comparison
strengths at c5c2614f5 gave −26.1 and −10.5. The size of the effect
varies considerably with the drum. With the revised wire load the
same three hits gave −26.8 and −10.5 dB. All 126 solved release
renders were finite and nonzero. Only the 24 snare renders with
wires engaged changed, by at most 0.78 dB in overall level.

Estimate the residual loss into unresolved coil motion on the two
coupled fundamental modes. Integrate squared fundamental displacement
over the strand nodes, multiply by the mobile node mass and per-step
strand loss, average across lanes and project with the squared underside
participation and inverse modal mass. Divide the old retention by one
plus this contribution. This passive diagonal approximation uses the
existing strand loss as a scale. The effective amount of rubbing beyond
the resolved wire impulses is uncertain. No new loss applies with the
strainer released. The Studio pair gains about 7.75 and 36.14 per second
of amplitude decay at rest. The wire sound itself keeps its own decay.

Repeat the five-kit, 24-stroke test above. At 75–370 Hz relative to
5–15 ms, the median across kit and strength medians changed as follows.

| Window | Before | Revised |
| --- | ---: | ---: |
| 15–30 ms | −2.31 | −2.93 dB |
| 30–60 ms | −11.82 | −13.21 dB |
| 60–100 ms | −24.21 | −25.18 dB |
| 100–180 ms | −31.96 | −32.63 dB |

Within-tier broadband similarity at 45–110 ms fell from 0.648 to
0.617. Low-band similarity at 110–200 ms stayed high at 0.935.
Compare broadband and four bands split at 75, 370, 1500, 4000 and
8500 Hz, relative to 0–30 ms broadband. Use the seven windows from
0–300 ms with boundaries at 5, 15, 30, 60, 100 and 180 ms. Mean
absolute error against the three ENST close-mic track 001 medians
fell from 3.72 to 3.53 dB. Against the recorded thirds on DRSKit,
CrocellKit and Big Rusty the errors moved from 3.05, 4.07 and 4.36
to 3.03, 3.96 and 4.49 dB. Increasing tension glide and its response
speed made the early pitch more sensitive to impact velocity, but
failed to reduce the late repetition. Strong strain-dependent damping
over-shortened hard hits. Neither change was retained.

For the 18 ENST replays, take 76 strong snare hits clear of other
non-hat strikes by 183 ms. Align each to 20% of the close attack peak
and reference each channel to its own first 15 ms. Compare broadband
and 90–370, 370–2600 and 2600–11000 Hz in intervals split at 0, 15,
35, 60, 100, 150 and 200 ms. Mean absolute differences dropped from
3.64 to 3.28 dB on the close bus and 4.41 to 4.25 on overheads, but
rose from 3.42 to 3.48 on the wet mix. MDB six-band errors changed
by at most 0.01 dB. This improves the body of an exposed snare more
than the balance of a kit.

In a randomized audio check I identified the synthesized side in
12 of 12 pairs of two hits each, using three strength groups each
from DRSKit, CrocellKit, Big Rusty and Virtuosity. I heard the same
kit and recording sets earlier. Pitch, drum, microphone and capture
differences were uncontrolled. This is a diagnostic and gives no
estimate of unfamiliar listeners' accuracy.

### Independent listening check at 2ee03bde5

A fresh GPT-6.3 Astra listener received only the task, playback
instructions and six numbered audio files per round. It had no
prior project conversation, examples with labels or access to the
key through the listening instructions. It reported hearing the
sounds directly. The key was scored separately, with no feedback
between rounds.

Use DRSKit, CrocellKit, Big Rusty and Virtuosity snare close recordings
and the first four kit snares from the 24-stroke comparison above.
The diagnostic renderer matched all 120 strokes across all five
presets byte for byte when rebuilt from the committed engine. Take
equal numbers per source and strength third. Use mono 24 kHz, 400 ms
per hit with 18 ms before onset, a 60 ms fade at the end and equal
RMS after trimming. Use a shared peak margin and 16-bit PCM.

* For each A/B trial play two different strikes on one snare and two
  on the other. Pick the simulated side. The listener chose the
  recording on all 24 trials and confirmed which label it intended.
  Verify the key by correlating each supplied hit against both possible
  positions for its original render. All 48 rendered hits matched in
  the expected position above 0.99999.
* Play single hits A, B and X. A and B have different origins. Ask
  whether X shares its origin with A or B. All 72 hits were distinct
  and unused in the first round. The listener scored 12/12 with X on
  the same instrument and 11/12 with X on a different instrument from
  the matching category. It cited how the stick crack blends into the
  buzz and ring. It associated the sharper attack with real drums in
  the first round, where that judgment was reversed.

The distinction survived a change of instrument. These tests share
a listener and source collections. Recording noise, processing, pitch,
mic placement and room signatures remain available cues. The result
does not establish a preference, a specific defect or human detection
rates. The stimulus files remain outside the repository.

### Separating snare shell motion from the wire return

On Studio maple at 18f1e5e7b, most hits shared a pitched edge near
1110 Hz. The kit has a 14-inch steel snare. Its shell oscillator was
at 1110.6 Hz and the axial air resonance at 1227.6 Hz. Suppressing
only the air contribution left the edge intact. Suppressing shell
radiation moved the median peak to 1221 Hz and increased its
interquartile range from 8 to 292 Hz.

Use the same 24 upper-mic strokes per kit as the strainer comparison.
Start at 9% of the initial high-passed peak, window 20–60 ms with a
Hann taper at 24 kHz and zero-pad to a 1 Hz grid. Locate the most
energetic contiguous 60 Hz in 800–1500 Hz. The grid interpolates
the peak, with only 40 ms of actual observation. Compare the spread
of the peak centres and the median band level relative to broadband.

| Kit | Peak IQR before → after (Hz) | Band before → after (dB) |
| --- | ---: | ---: |
| Studio maple | 8 → 386 | −10.8 → −10.8 |
| Bop club | 524 → 524 | −14.9 → −14.9 |
| Arena birch | 12 → 110 | −10.2 → −10.3 |
| Dry funk | 10 → 59 | −12.0 → −12.4 |
| Quiet practice | 364 → 324 | −12.6 → −12.6 |

DRSKit, CrocellKit, Big Rusty and Virtuosity gave 369, 220, 274
and 18 Hz respectively. ENST gave 133, 284 and 151 Hz. A fixed
pitch can be legitimate. The defect was a separate velocity impulse
into the same shell tone before the stick had even compressed.
The toms did not show the same pattern across sizes, so their
excitation is unchanged.

Use the leading quadratic radial envelope of an oval deformation
as an effective displacement at the snare tip. Keep the single
orientation-averaged shell oscillator and its fitted mass scale.
Feed the overlap into the existing contact solve in both directions,
including for overlapping hands. This omits angular splitting of the
shell. Keep the explicit hoop drive on cross-sticks. Driving the axial
air resonance through the tip as well concentrated four kits near
830–890 Hz and reduced differences between kits. Leave that path alone.

With only the contact change the 850–2100 Hz deficit grew by
0.65 and 0.72 dB on the two successive ten-second MDB windows.
Apply the existing shell material factor to the two low clusters
of split resonances excited at peak compression. The deficits
now grow by only 0.11 and 0.13 dB. Average six-band errors over
23 tracks move from 2.78 to 2.80 and 3.22 to 3.24 dB, while the
10 ms time-frequency errors move from 4.41 to 4.40 and 4.81 to
4.80 dB. For the 76 ENST backbeats, close, overhead and mix errors
move from 3.28, 4.25 and 3.48 to 3.33, 4.26 and 3.47 dB.
The benefit is local to the exposed ring.

A second fresh GPT-6.3 Astra listener heard a new random draw
of 24 A/B/X matches from the same collections and revised kit
renders. It matched 11/12 within instruments and 12/12 across
instruments. The total was unchanged at 23/24. It cited ring pitch,
decay, attack and buzz. This provides no evidence that the broader
distinction has disappeared.

In a separate blind check that listener heard a recorded reference
followed by the old and revised versions of one strike in random
order. On 24 trials it reported 15 ties, six closer to the old
render and three closer to the revision, with low confidence.
Retain the contact correction for the premature shell impulse and
the reduced fixed ring. There is no demonstrated preference for
the revision. The 126 solved release renders were finite and
nonzero. The 99 non-snare files were byte-identical and the
largest snare level change was 0.64 dB on a hard cross-stick.

### Travel time of wire noise through the snare

The contact pressure originates at the resonant head. Both direct
capsule paths now use the distance from their respective head.
The airborne wire return to the batter still waited two shell
traversals. Use one, with the existing whole-sample rounding,
before scattering. At 48 kHz and 5.5 inches that is 20 samples
instead of 39. Check the first nonzero pressure at four depths
and clear both the pending arrival and scattered tail on release.

For the 24 Studio hits, the median signed lag of the strongest
absolute top/bottom correlation at 1.5–9 kHz moved from −0.92 to
−0.50 ms (bottom leads). Mean absolute peak correlation was 0.149
before and 0.140 after. Use 80 ms from the top onset and ±1.25 ms
search. The two solo renders include room paths. The full-band
5.5% onset difference remained near zero, unlike the older 0.42 ms
measurement above. Changing the return path leaves the coupled head
motion alone. It does not correct the early bottom pressure in the
lower bands.

### Separating the first wire collision from the rattle

Keep the resolved contact force and its sound immediate. Spread
only the power driving the unresolved coils over three cascaded
stages. Each time constant is half the nominal strand length divided
by the estimated transverse wave speed for its material and tension.
The number of stages is fitted. Unit DC gain preserves integrated
power for an isolated impulse before displacement gating, filtering
and mixing. This is a distribution of travel times, not a discrete
delay or a simulation of each turn. Preserve power in flight across
live retunes and clear it on damping.

Use 29 DRSKit, 98 CrocellKit and 40 Big Rusty paired hits. Align both
channels to the first 9% of the initial top peak after a 45 Hz
high-pass. Filter at 3–10.3 kHz with a fourth-order Butterworth
bandpass at 24 kHz. On the bottom mic, the first half-millisecond
bin above 10% of the largest bin power in the first 105 ms had
medians of 11.5, 11 and 14.5 ms respectively.

For the level comparison, measure that band and 380–2800 Hz relative
to each mic's broadband level over the first 100 ms. Use boundaries
at 0, 2, 5, 8, 12, 18, 30, 50, 80, 120, 200 and 260 ms. Take medians
within each strength third. Average absolute differences equally
over thirds, libraries, time bins, mics and bands. The baseline here
includes the one-way cavity correction at 594ab1a6d.

| Kit, 24 strikes each | Bottom onset before → after (ms) | Level error before → after (dB) |
| --- | ---: | ---: |
| Studio maple | 7 → 10.5 | 5.17 → 4.78 |
| Bop club | 7 → 10 | 5.14 → 4.66 |
| Arena birch | 7.5 → 11 | 5.19 → 4.83 |
| Dry funk | 6.5 → 10 | 5.61 → 4.96 |
| Quiet practice | 7 → 10.5 | 5.11 → 4.67 |

Most of the improvement is in the first 18 ms. Later high-band
levels on both mics got somewhat worse. Studio bottom high-band
share over the first 100 ms rose from −8.2 to −7.7 dB versus
−11.2, −9.3 and −13.3 dB on the recordings. Spreading amplitude
with 18% immediate return gave lower paired error (4.67 dB on
Studio) but lost more buzz-roll detail. In the 0–300 ms press
comparison, error went from 3.41 to 3.71 dB with that variant
and 3.48 dB with power spreading.

Compared with 9b2cf2803 before both timing changes, the 23 MDB
tracks gave six-band errors of 2.80 → 2.77 and 3.24 → 3.21 dB
on the two successive windows. The 76 ENST backbeats gave
3.33 → 3.63 dB on the snare mic, 4.26 → 4.30 overhead and
3.47 → 3.40 in the mix. These results support a specific onset
correction. They give little evidence of a gain across full kits.

A third GPT-6.3 Astra listener with no project history did the
same blind source-matching task on fresh draws, with no feedback.
Each trial used distinct hits. The two short tests excluded hits
in the full test but could draw from one another's pool. Reapply
equal RMS within each excerpt and fade both edges over 5 ms
for the short tests.

| Audio relative to onset | Same instrument | Different instrument | Total |
| --- | ---: | ---: | ---: |
| −18 to 382 ms | 12/12 | 9/12 | 21/24 |
| −8 to 40 ms | 11/12 | 11/12 | 22/24 |
| 60 to 300 ms | 11/12 | 10/12 | 21/24 |

Despite low reported confidence on the attacks, the listener
matched across instruments using only that part of the sound.
It cited the click and underlying thump there, then pitched ring,
buzz texture and decay in the later excerpts. Both windows contain
cues. The small differences between scores on different draws
cannot rank the revisions. Matching the origin of X does not
require correctly naming which source is simulated.

Of 126 solved release comparisons, all were finite and nonzero.
Only the 24 snare clips with wires enabled changed from 9b2cf2803.
The largest level change was 0.053 dB on a soft rimshot.

### Hi-hat clutch motion and rim impact work

At d3ffc861d the tip directly loaded the lower plate with a gain
of 0.65 times the closed fraction. At 74% open, three solved
strikes at 64% radius and speeds 0.4, 0.73 and 1.0 never closed
the local gap in the first second. The lower plate still received
16.9% of the tip weighting. Conversely, an estimated random rim
velocity could do work on a stationary pair.

Now the tip loads the upper plate and two shared rocking axes.
A uniform disc gives inertia MR²/4 about a diameter. This uses the
solved mass when available but neglects nonuniform inertia. The
18–34 Hz clutch resonance depends on mount firmness. The underside
support stays fixed. At a sampled rim sector, both the approach
and the inverse effective mass include the clutch and three
bending families on each side. Roughness can close a gap. Only
positive closing speed can transfer momentum. A normal impulse J
removes Jv − J²/(2m_eff) from resolved kinetic energy. The same
signed projections measure speed and apply the impulse, including
when two tips load opposite sides of the clutch.

| Opening | Samples transferring more than 1 µN s | Total work (mJ) |
| --- | ---: | ---: |
| Closed | 3716 | 32.07 |
| 50% | 698 | 26.32 |
| 74% | 88 | 9.24 |
| 100% | 0 | 0 |

These are three one-second traces combined in the mechanical
trial before acoustic calibration. Adjacent samples can belong to
one impact. Effective clearance, compliance and short-wave motion
are estimates. One of 16 sectors is sampled per frame. The power
envelope drives both local rattle and travelling waves without
feeding back into the physical bank. The work identity applies
only to the resolved collision. There is still statistical upper
plate excitation, and the pedal linkage has its own impulses.

Compare ENST close-mic isolated hits from drummer 2 (006, 007,
005) and drummer 3 (007–010), five strikes each, to the three
speeds above. Use median features per drummer and opening. Align
at 12% of the first 99 ms peak after a 70 Hz high-pass. Measure
level relative to the first window, strongest 50 Hz slice between
625 Hz and 9.7 kHz, and six power shares with edges at 0, 600,
1200, 3200, 5200, 7800 and 12000 Hz. Use 0, 15, 60, 140, 280, 500
and 825 ms as boundaries, stopping at 280 ms for closed hits.
Average absolute dB differences equally across features, windows,
drummers and openings. Pedal positions and velocities are proxies.

| Version | Closed | Half | Open | Wide | Mean |
| --- | ---: | ---: | ---: | ---: | ---: |
| d3ffc861d | 2.66 | 3.79 | 2.89 | 3.76 | 3.28 |
| Rocking and unilateral contact alone | 2.60 | 3.86 | 2.91 | 3.75 | 3.28 |
| Including impact-driven short waves | 2.54 | 3.66 | 2.62 | 3.75 | 3.14 |

The level error fell from 3.75 to 2.83 dB. Broadband noise alone
gave 3.08 dB overall but reversed soft versus hard attack brightness
and masked the returning waves. Reject that variant.

Across 18 ENST excerpts, retain 511 hat strikes with 60 ms clearance
before and 125 ms after from other hat notes. Allow the rest of
the kit to play. With 0, 15, 55 and 125 ms boundaries, average
errors fell from 4.55 to 4.43 dB at the close mic, 4.92 to 4.79
overhead and 4.77 to 4.70 in the mix. The 101 closed-to-open
transitions improved from 3.95 to 3.62 dB close. Open-to-closed
was still 5.90 dB. On 23 MDB tracks the six-band level errors
moved only from 2.77 to 2.76 and 3.21 to 3.20 dB in successive ten
second windows. The highest band lost about 0.7 dB in both.
Listening still exposes a hollow open ring. The wide-open model
misses the strong pitched attack of drummer 3.

All 126 solved release comparisons were finite and nonzero.
Only the 15 hat clips changed. The loudest closed strike dropped
2.79 dB in RMS level and the loudest half-open strike gained
1.75 dB. The rotation is mechanical only, so the wireframe still
shows bending without rigid clutch motion.

### Open hi-hat attack and bow vibration

Compare against d4575ef83. I heard a midrange rush masking the
tip on separated plates. Muting just the filtered noise driven
by the rasp and body envelope removed about 7 dB of excess
1.1–2.1 kHz attack power in a solved Studio trial. It also
left little pitched sustain. Fade this rubbing component with
opening and let short waves circulate on the calibrated pair
as well. Its fixed reflections need less release than the moving
returns on a solved pair. Scaling the direct tick inversely with
strike speed made soft notes brighter than hard ones in a trial.
The new tick follows hand speed and tip hardness.

The solved hat shares 48 families between its plates. At
construction, select up to four additional upper bow branches
from the smooth blank outside the retained set. Rank each by
radiation strength squared times mean squared displacement
at 32, 48, 64 and 80% radius. Interpolate a local load for
each contacting tip. Reuse the ride's four contact resonators,
with less diffuse drive, frequency-dependent loss and extra
damping on rim closure. A louder version made isolated pitches
stand out and increased wide-open level error from 1.36 to
2.73 dB. The retained version gives 1.69 dB. These are clusters
with fitted gain and loss, using mean finish corrections.
They do not have independent angular splitting or feed the
contact solver. The diffuse power adjustment is approximate.

Use the three speeds above at 64% radius, ENST close hits,
Big Rusty close samples and Virtuosity overheads. The last
two supply 24 and 12 wide-open hits, 16 each half-open,
and 16 Virtuosity three-quarter hits. Compare median features
per collection and opening. For each window measure relative
level, five power fractions and the strongest 40 Hz slice
within each band relative to that band's power. Use a Hann
window, 2 Hz FFT bins, edges at 110, 1100, 2100, 4000, 6200
and 11500 Hz, and intervals 0–42, 60–140, 165–260, 300–475
and 500–730 ms. Average absolute dB differences equally over
features, windows and collections. The last column uses the
first attack of each of 12 Paiste open hat check demos,
0–12, 12–40 and 40–85 ms after crossing 12% of the first
third-second high-passed peak. This separate check was
consulted during iteration and is not an independent blind test.

| Studio pair | Half | 74% | Wide | Paiste attack |
| --- | ---: | ---: | ---: | ---: |
| Calibrated before | 2.77 | 2.37 | 2.67 | 3.63 |
| Calibrated after | 2.73 | 2.13 | 2.16 | 2.92 |
| Solved before | 2.41 | 2.07 | 2.45 | 3.56 |
| Solved after | 2.37 | 1.68 | 1.95 | 2.83 |

The solved wide-open 1.1–2.1 kHz attack share went from
−7.3 to −13.6 dB against roughly −13 to −14 dB recorded.
I heard the tip more clearly, though the ring remains less
focused than drummer 3's. On the previous six-band ENST
measure alone the calibrated mean fell from 3.05 to 2.85 dB
and the solved mean rose from 3.14 to 3.21 dB. The solved
wide-open result for drummer 3 worsened from 3.75 to 3.98 dB.
Its dominant attack is around 575 Hz, across the 600 Hz band
boundary from the simulated 676 Hz peak. Instrument sizes,
velocities, pedal travel and microphone positions are unmatched.

For the same 511 in-context ENST hits as above, the mean errors
in dB show a modest benefit at the close mic and in the mix,
with a small deterioration overhead.

| Pair | Close | Overhead | Mix |
| --- | ---: | ---: | ---: |
| Calibrated before | 4.60 | 4.74 | 4.54 |
| Calibrated after | 4.53 | 4.85 | 4.50 |
| Solved before | 4.43 | 4.79 | 4.70 |
| Solved after | 4.29 | 4.83 | 4.62 |

On the solved close channel, closed-to-open error fell from
3.62 to 3.35 dB. Open-to-closed remained high at 5.91 dB.
Listen to drummer 2, phrase 045, seconds 2.5–5.5. The simulated
closures sound heavily accented and the preceding open notes
last longer. On the recording, power above 5.5 kHz after the
4.208 s open hit falls about 30 dB by 230 ms, compared with
about 8 dB simulated. The transcription gives note times,
without continuous pedal positions. The comparison driver
switches directly from 74% open to closed on the following
note and adds a stick hit. This combines a pedal impact with
a tip stroke at the same instant. Distinguish that performance
assumption from a defect in free decay. The 23 MDB mixes moved
from 2.76 to 2.77 and 3.20 to 3.21 dB on the two windows.
I hear the change most clearly on isolated open notes.

All 126 solved release comparisons remained finite and nonzero.
Only the six half-open and wide-open clips changed. The largest
RMS change was a 1.90 dB reduction on the soft wide-open hit.

### Note-selected hi-hat articulation versus pedal motion

The accent above also occurs in actual pad dispatch. A GM
open or closed note from a device without CC4 selects a gap
alongside its stick hit. The engine inferred a pedal velocity
from that jump and the time since the previous movement. A
full-travel switch after a pause could produce a maximum-speed
pedal collision on top of even a soft stick hit.

Treat a gap attached to a hat tip or shoulder strike as an
articulation. Apply the new aperture to the ringing plates and
their damping, with no extra foot impulse. A separate CC4 packet,
explicit pedal movement or foot note still drives the pedal.
Record the aperture change before the contact so replay has the
same damping and no spurious pedal event. Existing recordings
that contain explicit motion retain it.

On the same ENST performance comparison at 74% opening, removing
the inferred pedal blow reduced open-to-closed close-mic error
from 5.91 to 4.49 dB over 100 strikes. Across all 511 hits the
close, overhead and mix errors moved from 4.29, 4.83 and 4.62
to 4.04, 4.84 and 4.61 dB. In phrase 045 I heard the sharp
foot accent disappear. Open notes still lasted longer than
the recorded ones. The annotations do not specify when the
player began lowering the pedal.

Repeat using the pad defaults of full travel and 72% radius,
retaining the comparison driver's estimated velocities. Over
100 open-to-closed notes, the errors in dB were as follows.

| Version | Close | Overhead | Mix |
| --- | ---: | ---: | ---: |
| Calibrated before | 5.90 | 5.57 | 4.67 |
| Calibrated after | 4.60 | 5.32 | 4.48 |
| Solved before | 5.86 | 5.50 | 4.57 |
| Solved after | 4.45 | 5.21 | 4.39 |

Compare close-mic power above 5.5 kHz in the first 60 ms of
the closed stroke with the preceding open stroke. Median contrast
fell from +11.9 to +4.5 dB calibrated and +9.3 to +1.9 dB solved.
The recorded contrast was −5.9 dB. The remaining difference
could include articulation, position, mic response and bleed.
These comparisons use inferred performance controls, not
measurements of the drummer's pedal or MIDI output.

### Overlapping hi-hat contacts

The latest tip velocity used to change the scatter gain on the entire
remaining wash. Track the subset launched against loaded rims by
each stick, including rebounds. Limit it to the admitted impulse
when the wash saturates. Releasing the pedal can unload this subset,
but closing it cannot add scatter to an earlier free strike.

Repeat the 511-stroke comparison at full travel. Over the 100
open-to-closed transitions, the mean absolute high-band contrast
error fell from 11.0 to 10.5 dB calibrated and 8.6 to 8.0 dB solved.
Median contrasts were still +4.0 and +1.5 dB. The corresponding
close-mic spectral errors fell by only 0.02 and 0.01 dB. Overhead
errors increased by 0.07 and 0.08 dB and mix errors by 0.02 dB each.
The correction matters for contact history. The audible difference
in the groove is small. Removing the entire calibrated tip spray
reduced contrast error further to 5.7 dB but increased close spectral
error from 4.60 to 5.80 dB, so retain that source.

### Open hat travel for pads without CC4

The ENST annotations give open/closed events but no gap or pedal
trajectory. A fully free pair has a conspicuous steady pitch in
phrases like drummer 2, 045. I hear more of a short sizzle in the
recording. Sweep 6, 15, 30, 50, 74 and 100% travel in six excerpts
(037, 039, 045, 049, 058 and 062). Compare 15, 30 and 100% over
all 18 with the same strike estimates and the corrected contact
history. Mean absolute errors in dB use the same 511 strokes as
above. Contrast uses only the 100 open-to-closed changes.

| Pair | Travel | Close | Overhead | Mix | Contrast |
| --- | ---: | ---: | ---: | ---: | ---: |
| Calibrated | 100% | 4.58 | 5.06 | 4.85 | 10.5 |
| Calibrated | 30% | 4.14 | 4.71 | 4.38 | 4.6 |
| Calibrated | 15% | 4.14 | 4.95 | 4.50 | 4.4 |
| Solved | 100% | 4.36 | 5.05 | 4.90 | 8.0 |
| Solved | 30% | 3.94 | 4.56 | 4.39 | 6.1 |
| Solved | 15% | 3.95 | 4.77 | 4.45 | 5.4 |

Excluding the six sweep excerpts leaves 323 strokes. At 15% the
mix errors fell from 5.01 to 4.60 and 5.07 to 4.59 dB. These are
the same three players. This checks the direction of the effect
across passages, without establishing how a new kit will behave.

30% scored better in the mix. Prefer 15% for new maps for the
contrast and the duration of the open sound. For repeated open
notes the median close level at 55–125 ms relative to 0–15 ms
was −4.1 dB recorded, −3.9 and −3.4 dB at 15%, and −2.2 and
−1.9 dB at 30%. Closed notes still ring too long. This choice
does not change the free plate model. It is a performance assumption
for the open pad, including remaps and the pad's Play button.
Legacy saves use 100%. Live CC4 from the same device and channel
continues to set the gap directly.

For a counterexample, listen to drummer 3, 066, from 2.5 to
5.5 seconds with the solved kit. At 15% the fast repeated hats
sound separated and bright. At 30% the wash bridges more of
the gaps, closer to the recorded phrase. Full travel leaves
a conspicuous pitch under it. The control belongs to the pad
map so a player can choose that articulation per kit.

### Moving reflections on the calibrated hi-hat

Against 2e39edcc2, mute each source in turn on three wide-open
Studio strikes. The 506 Hz peak survives muting the returning
waves and the tip spray. Removing the returning waves actually
raises median peak autocorrelation from 0.51 to 0.64. Removing
unresolved rim drive instead lowers it to 0.38 but increases
wide-open spectral error from 2.16 to 2.31 dB. Increasing the
low-frequency radiation cutoff to 684 Hz also hurts this test
(2.29 dB). A pronounced pitch is plausible. ENST drummer 3
track 010 explicitly specifies wide open. Its peak autocorrelation
is 0.47, Big Rusty 0.62 and Virtuosity 0.28. Use the largest
positive autocorrelation at lags 48–1249 samples divided by
zero-lag energy, Hann window at 80–320 ms, 150 Hz to 14 kHz,
48 kHz mono, then take the median across strikes.

The calibrated pair was the only one of the two using fixed
return directions. Send its existing plate motion through the
same orthogonal rotation and aperture-dependent release as
the solved pair. This changes where a returning wave travels
without adding energy at the rotation. Keep the original
frequency and rim excitation. The peak remains at 506 Hz but
the ringing sounds less stationary, with median autocorrelation
0.38. In the same window, the strongest 25 Hz slice above 4 kHz
rose from −18.8 to −14.7 dB of total power, closer to the
recordings (−17.2, −12.6 and −12.9 dB respectively).

Repeat the isolated measurements in “Open hi-hat attack and
bow vibration”. Mean absolute feature errors in dB follow.

| Calibrated | Half | 74% | Wide | Paiste attack |
| --- | ---: | ---: | ---: | ---: |
| Fixed | 2.73 | 2.13 | 2.16 | 2.92 |
| Moving | 2.73 | 2.13 | 1.75 | 2.43 |

Wide-open improvement is largest against Virtuosity (1.93 to
0.98 dB). Drummer 3 worsens from 2.04 to 2.10 dB and the older
wide-open six-band comparison rises from 2.51 to 2.54 dB.
Keep the distinction between ordinary open and wide open.
Over 511 strokes in context at full travel the close, overhead
and mix errors change from 4.58, 5.06 and 4.85 to 4.47, 4.91 and
4.76 dB. At 15% they stay at 4.14, 4.95 and 4.50 dB to two
decimal places. The half-open model still sustains longer
than the isolated drummer 3 example.

Using the full motion at every gap reduced half and 74% error
to 2.60 and 1.92 dB, but lost too much periodic detail. For
the 74% check, first-difference the close signal from 32 to
192 ms, normalize its autocorrelation by zero-lag energy and
sum the squares at lags 48–649. Median sums were 4.00 and
2.05 for the ordinary open ENST examples, 0.81 for Virtuosity
three-quarter, 1.18 for the prior calibrated pair and 0.54
in the trial. The internal wash regression also failed. Use
the existing free-rim fraction (opening to the tenth power)
to fade in the calibrated bank's motion and release together.
The resulting median sum is 1.15. This is a fitted transition.
The solved bank keeps its own motion across the full range.

Swap just the hat piece in the isolated fixture for the one
from each of the ten factory kits. Keep gap, velocity, strike
radius and recorder fixed. Several share pieces. Wide-open
error fell on all nine conventional pairs, including Dry funk
(13 inches, 2.49 to 2.12 dB) and Arena birch (15 inches, 2.20
to 1.93 dB). The perforated practice pair had no change. This
checks the direction of the change across sizes against the
same reference pool. Individual products remain unmatched.

The release comparison rendered 126 clips per model. All were
finite, non-silent and within full scale. Every solved clip
matched the previous revision byte for byte.

### Hi-hat motion between clamped and free

Compare against 9d54e8ed4 at 50% travel. The ENST half-open hits
lose treble progressively faster. The close and both overhead
channels agree on the direction. Big Rusty has a much longer
tail. Measure median power relative to the first 80 ms in successive
80 ms windows after a second-order 4.5 kHz high-pass.

| Source | 480–560 ms | 720–800 ms |
| --- | ---: | ---: |
| ENST drummer 2, 007 | −43 | −64 |
| ENST drummer 3, 008 | −30 | −54 |
| Big Rusty half | −13 | −17 |
| Virtuosity half | −20 | −36 |
| Calibrated before | −17 | −24 |
| Calibrated revised | −19 | −40 |
| Solved revised | −18 | −37 |

Removing impact radiation barely affected the late hiss. Removing
the running tip spray and its feed to returning waves cut about
19 dB from the calibrated 480–560 ms band. Accelerating just the
spray decay exposed a pitched residue. Let the same loss act on the
motion and returning waves. Approximate slip with the running
short-wave envelope, so strong strokes can release a settling pair.
A narrower region of intermittent loading lets the upper plate rock
against the clutch and drives longer bending waves. Keep the lower
stand and the foot's air pulse separate. These are fitted responses
to pedal travel. They do not measure absolute contact pressure.

Applying the narrow rocking curve to friction as well made the
quiet stroke sustain *less* as the pedal opened toward halfway.
Weight friction by remaining pressure over a broader range. The
existing raw 20 dB decay check at velocity 0.73 now gives 100, 370,
510 and 770 ms at closed, quarter, half and full travel. The rejected
trial gave 100, 400, 430 and 770 ms. A sweep in five-point steps
from quarter to half gave 370, 400, 430, 450, 490 and 510 ms.

Repeat the isolated three-speed test and average the six-band
comparison error across the four sources above. Half-open error
falls from 3.46 to 2.73 dB calibrated and from 3.36 to 2.83 dB
solved. The separate attack comparison (five band shares and
40 Hz peak concentrations over the first 42 ms) falls from 2.61
to 1.80 and 2.22 to 1.70 dB. At 74% travel the level-envelope
error rises from 1.64 to 1.82 and 1.39 to 1.60 dB. The model
still sustains too much in the middle of the ENST half-open hits.

Force open notes to 50% travel across the 18 ENST excerpts.
For 511 usable strokes, close, overhead and wet mix errors change
from 4.11, 4.60 and 4.34 to 3.98, 4.63 and 4.28 dB calibrated,
and from 3.95, 4.53 and 4.41 to 3.90, 4.59 and 4.34 dB solved.
The overhead tradeoff is small but consistent. The excerpts do
not specify continuous pedal travel. This checks repeated hits
in context and cannot establish perceptual equivalence.

At the default 15% pad opening, calibrated groove errors change
from 4.14, 4.95 and 4.50 to 4.14, 4.96 and 4.51 dB. Repeat the
half-open isolated comparison with 24 strikes per model. Vary
velocity by up to 0.048 around 0.35, 0.65 and 0.95, radius by
up to 0.12 around 0.64 and angle by up to 0.5 radian. Six-band
comparison errors fall from 3.47 to 2.49 dB calibrated and 3.11
to 2.69 dB solved. This varies the playing conditions while
reusing the same reference recordings.

Both release fixtures produced 126 finite, non-silent clips within
full scale. Only the three half-open clips per model differed from
9d54e8ed4. All first-second samples of the three-speed closed,
half-open and wide-open diagnostic clips matched the corresponding
release renders exactly.

### Timpani mallet work at first contact

At e521d112a, a 28 g mallet arriving at 7 m/s retained all 0.686 J
while a separate velocity step excited seven upper head partials.
Measure immediately after dispatch, before the first integration step,
on the resting 26-inch, 142 Hz drum at radius 0.66. Sum half the squared
modal speeds divided by their respective inverse masses over both axes.

| Mallet | Previous upper modes (J) | Revised upper modes (J) | Remaining mallet (J) |
| --- | ---: | ---: | ---: |
| Soft felt | 0.23282 | 0.02404 | 0.3423 |
| Hard felt | 1.19116 | 0.03936 | 0.3860 |
| Leather | 5.05784 | 0.04830 | 0.4671 |
| Wood | 7.70160 | 0.04760 | 0.5112 |

Use the existing contact and impulse projections with a short-wave
patch P derived from the tip footprint. For closing speed u and
mobility G = 1/m + P M⁻¹ Pᵀ, apply J = f max(u, 0) / G and subtract
J/m from the mallet speed before the distributed contact solve.
The energy change −Ju + GJ²/2 is nonpositive for the fitted fraction
0 ≤ f ≤ 1. This includes motion already in the head. Coincident initial
impulses use event order. Tests cover moving surfaces, separation, four
mallets and four radii. This bound covers the contact step alone.
The separate air and shell drives and unresolved radiated noise remain
empirical.

Reuse the soft-felt comparison in “Timpani attack and pitch” above.
Add groups 1D, 2B, 3B, 6B and 6J for 54 recordings in all. Simply
deleting the velocity step increased mean absolute error from 7.74 to
8.97 dB. With passive transfer, a common upper-mode radiation weight
and a 1.9 kHz, 95 ms unresolved contact band, error fell to 6.72 dB.
Flooring every descriptor at −60 dB reduced the difference to 5.06
versus 4.88 dB. The intermediate strength got slightly worse under
that floor (4.74 to 4.89 dB). Treat these as calibration groups.
Neither the unknown mallet construction nor the noise floor permits
a perceptual ranking of the four tips from these scores.

All 132 release comparisons in each cymbal mode produced finite,
non-silent audio within full scale. Only the twelve timpani renders
per mode changed relative to e521d112a.

### Snare contact across the bed and lower shell groups

A listening report suggested comparing how long a narrow note remains
prominent, as well as comparing broad band levels. In the high-velocity
Studio maple centre fixture the strongest contiguous 70 Hz above 400
Hz remained centred near 853 Hz from 55 to 320 ms. Silencing only the
radiated wire pressure left it intact. Muting the structural bank removed
it. At other strike angles a different peak near the bottom of the
analysis band persisted. The quadrupole can move the underside of the
head under the wires, but neither its displacement nor its reaction
was included at the contact points.

Project both quadrupole axes at the actual strand offsets, returning the
impulse through those same shapes. Retain the estimated underside
participation. Apply the existing unresolved strainer drag independently
to the two low structural clusters, with an effective modal mass of
50 g. This is an estimate of loading on coupled hoop and head motion,
not a measurement of the hoop mass. Unloading leaves the upper clusters
alone. A separate increase in broadband bead pressure follows squared
contact force, with one quarter of the unfiltered grain mixed back in.
There is no new noise generator or second strike.

Compare 29 DRSKit, 98 CrocellKit and 40 Big Rusty top-mic hits in
thirds by velocity with 24 model hits in three groups. Use the same
velocity and angle variation as the half-open hat check, around radius
0.30. Start at 9% of the initial peak after high-pass filtering at 45 Hz.
Use Hann windows bounded by 0–22, 20–60, 55–120, 120–210 and 210–320 ms
at 24 kHz. Find the strongest 70 Hz interval within 400–6000 Hz relative
to total window power on an interpolated 1 Hz grid. For spread, take
exp of the Shannon entropy in nats of 80 normalized 70 Hz bins.
Compare medians per group, averaging errors equally over libraries,
times and velocity groups. The envelope measure uses broadband and
75–370, 370–1500, 1500–4000 and 4000–8500 Hz relative to broadband
0–30 ms with boundaries at 0, 5, 15, 30, 60, 100, 180, 300 and 500 ms.

| Studio maple | Peak error (dB) | Spread error (bins) | Envelope error (dB) |
| --- | ---: | ---: | ---: |
| e4883b5cb | 3.02 | 14.6 | 3.82 |
| Quadrupole only | 2.82 | 14.2 | 3.89 |
| With strainer load | 2.63 | 12.8 | 3.90 |
| With bead adjustment | 2.63 | 12.8 | 3.92 |

For the loudest third the strongest 70 Hz interval inside 740–1420 Hz
at 210–320 ms moved from −10.6 to −14.6 dB. The references gave
−23.1, −28.0 and −14.8 dB. At 0–5 ms, 3.5–8.5 kHz moved from −25.0
to −23.3 dB against −17.5, −24.5 and −35.2 dB. The new attack is
still far from the brightest example. Reducing all structural decay
times by about a third overcorrected the peak measure on centre hits.
Spreading the shell impulse over the rising contact alone changed little.
Peak errors on preset indices 1 and 3 rose from 3.25 and 2.65 to 3.41
and 2.80 dB. A single kit is a poor target for all three libraries.

In 23 MDB performances with solved plates and half-open hats on OHH
events, six-band error changed from 2.77 to 2.74 dB in the first ten
seconds and 3.21 to 3.18 in the next ten. Short-time spectral errors
were 4.36 to 4.37 and 4.76 to 4.76 dB. Across 491 annotated SD, SDF
and SDNS events the strongest roughly 70 Hz interval in the full mix
at 80–180 ms was already weaker than in the recordings. Its absolute
error increased from 4.47 to 4.70 dB. These windows include other
instruments. The case for the change rests on contact consistency
and isolated tonal persistence, with mixed results in context.

Both 132-clip release sets remained finite, non-silent and within
full scale. Only the 27 snare articulations per set changed versus
e4883b5cb. The wires-off stick strike still gets the bead change.

#### Kick pressure at the two heads and in the shell

Rechecked the two beater articulations against 830b1c234. A soft strike
exposed a strong, isolated concentric overtone. The broad close pickup
above divided the ring's high-pass magnitude by the magnitude at the
assembled note. On the 22-inch, 55 Hz kick this added about 11 dB to
that path. The first diametric pair had the opposite problem. Its
weight included both an extra inverse frequency ratio and a fixed
attenuation, before the actual displacement, head participation and
spatial pickup factors.

Use the absolute ring magnitude at the two capsules. Convert between
mass-normalized heads for the common cavity load. Keep the weaker
transmission for the local patch. Weight the dipole pair once, with
additional cancellation between lobes only for distant radiation.
Like the tom, the two low coupled branches compare velocities of the
same patch. This changes radiation without changing the contact masses.
Simply reducing the broad field on both mics without separating common
pressure from local transmission increased front-mic error from 5.04
to 5.47 dB. Scaling the higher head pitches from the batter tap alone
also failed to improve the combined comparison.

A vent previously replaced the axial resonance with the much lower
Helmholtz resonance. Use the kick's spare contact resonators for the
first axial, radial and mixed pressure groups on both sealed and
ported kicks. For depth L and radius R use c/(2L), 3.83171 c/(2πR)
and the root sum of squares. Project the incoming force on the radial
J₀ shape. Odd axial orders reverse pressure at the opposite head.
The small vent still has a separate lumped response. The upper shell
groups start more quietly and persist longer, with less instantaneous
pressure from the beater. This is a rigid-cylinder estimate with
fitted radiation and loss. It does not resolve the port location,
a moving interior pressure map, or feedback from these bands to the
beater. Multiple overlapping beaters still share the latest patch
in this short-wave path.

For each articulation render 24 strokes around strengths 0.35, 0.65
and 0.95, radius 0.10 ± 0.045. Compare medians within each strength
third with DRSKit (28 held and 29 free), CrocellKit (51 left, 49
right), Naked Drums (50), Big Rusty (56 damped, 24 free) and
Virtuosity (16). Only DRSKit directly labels beater contact. Use
the front and outside channels from the first two libraries for the
opposite mic. Align at 9% of the early high-passed peak. Compare
relative level and six Hann-windowed band shares with boundaries
at 115, 240, 650, 1500 and 4000 Hz, floored at −55 dB. Windows
start at 0, 15, 60, 120 and 200 ms and end at 330 ms. Average
absolute dB differences equally across windows and reference groups.

| Studio maple error, dB | Before | Revised |
| --- | ---: | ---: |
| Beater, all measures | 5.29 | 4.84 |
| Beater, first 15 ms | 4.17 | 3.27 |
| Beater, 115–240 Hz share | 6.99 | 4.72 |
| Front, all measures | 5.04 | 4.95 |
| Front, 115–240 Hz share | 6.55 | 6.21 |

Repeat the six standard comparison hits at 12%, 50% and 88% of the
shell depth against the three inside groups. Errors fell from 4.38,
4.83 and 4.82 to 3.95, 3.99 and 4.18 dB. Of four other factory kits
the largest improvement was on the sealed kick (8.46 to 7.23 dB on
the beater side). Preset 2 was unchanged at 5.38 and preset 3 regressed
from 6.14 to 6.28. The front still lacks midrange against DRSKit.

For 23 MDB performances use solved cymbals and half travel on open
hat events. Exclude kicks with another within 220 ms and allow for
window edges. On 516 remaining hits, relative to 25–120 Hz in the
first 120 ms, the 120–320 Hz error fell from 6.69 to 5.49 dB.
Median balance was −11.6 recorded, −5.2 before, −7.4 revised. The
trial without additional far-field dipole cancellation gave 5.20 dB
error here, but a worse overall kit balance. Over the first and
second ten seconds respectively, six-band error fell from 2.74 and
3.18 to 2.68 and 3.10 dB. Short-time spectral error rose 0.02 dB
in both intervals and crest factor error increased by 0.25 and 0.17
dB. Removing individual paths on seven performances did not identify
one cause of the crest change. The sense of space and the remaining
purity of the note still distinguish some isolated strokes. These
measurements do not establish perceptual equivalence.

### Ride contact waves on a moving plate

The first blind listening rounds repeatedly identified the bell as
two unrelated sounds. Four high-frequency branches had independent
decays even as the plate below them moved. Compare against ca60c652b
with the same solved blank, contact history and microphone. Retain
the two strongest unused branches per short-wave band, partition
excitation by their estimated power, and rotate the two mass-normalized
velocities with the instantaneous plate motion. The rotation conserves
kinetic energy. The opposite signs at launch, scattering angle and
relative gains of tip noise and short waves are fitted approximations.
A missing neighbour leaves its partner alone. Hi-hats keep one branch
per band. Four and eight branches per band spread the onset too widely
in the same-phase trials. Feeding the ringing bands back through the
diffuse returns also worsened spectral agreement on the bell.

Use medians over three standard comparison strikes. For the first
200 ms use 50 ms Hann spectra at 10 ms intervals over 200–8000 Hz.
Effective bins are the inverse sum of squared power fractions.
Compare unit-length magnitude spectra 60 ms apart. The recordings
are 14 Paiste development and four check rides, Virtuosity overheads
and CrocellKit channel 10. The check set also informed evaluation
of alternatives here, so these comparisons are descriptive.

| Bell onset | Before | Revised | Range of recording set medians |
| --- | ---: | ---: | ---: |
| Effective bins | 12.0 | 29.5 | 17.5–37.7 |
| Spectral similarity | 0.920 | 0.877 | 0.834–0.865 |
| Peak absolute autocorrelation at 5–117 ms | 0.409 | 0.293 | 0.221–0.411 |

On the bow, level over 0–5 ms relative to 10–60 ms fell from
12.2 to 7.3 dB against 4.7–12.4 dB recorded. Time to 15% of
the first 150 ms energy rose from under 1 ms to 2 ms. The bell
remained 1.46–2.57 dB stronger over the first 100 ms. The bow
still spreads over too many bins and has too little upper treble.
The bell still lacks distinct low-mid resonances.

Compare relative level, four band shares and strongest line above
each band's mean at 10–100, 115–285, 320–610, 720–1130 and
1300–1800 ms. Use band edges at 100, 1300, 3000, 6500 and 11000 Hz.
Mean absolute bell errors in the four sets above went from
1.9/1.9/2.8/3.7 to 1.7/1.7/2.6/3.8 dB. Bow errors went from
2.5/2.9/1.5/3.7 to 2.5/2.9/1.4/3.9 dB. CrocellKit regressed
slightly on both. On the same 23 MDB grooves as the kick comparison,
six-band error was 2.67 and 3.10 dB over successive ten-second
windows. The original quiz clips remain fixed. No human retest of
these changes is included in these figures.

### Open-pad travel after the full-mix listening round

The listener identified all six five-second ENST comparisons against
e521d112a. The comments repeatedly mentioned space and the short,
quiet cymbal wash. All clips used mono fold-downs. One comparison
also had an incomplete performance. The local comparison script
missed drummer 3's crash at 1.376 s in 066. Over 1.38–1.64 s,
6–15.5 kHz measured −10.5 dB relative to the full clip in the
recording and −41.2 dB in the original replay. Replaying that event
at nominal velocity on 9b9375546 raised it from −40.6 to −12.0 dB.
The other five excerpts had all annotated attacks. Leave the original
answers and clips intact and exclude that pair from sound-only claims.

For the measurements below, check every annotation in the first
ten seconds of all 18 tracks, including simultaneous events. Restore
20 dropped strikes across six tracks. Approximate the numbered
crashes with a single crash, c4 with ride, ch1 with China where
present, and the extra toms with the nearest available tom. Use
the existing estimated strengths for the other notes. Earlier
ENST scores above use the original incomplete transcriptions.
Neither set specifies pedal position, continuous motion or hit force.

At 15% travel the treble on repeated open pads fades too soon. Use
the corrected replays to compare 15, 30, 40, 50 and 60%. Measure
6–15.5 kHz with a third-order Butterworth bandpass at 48 kHz.
Take levels relative to each channel over the passage excluding
the lead-in. Use 0–18, 20–55, 60–125, 130–200 and 210–300 ms
after 252 open notes. Drop windows extending within 3 ms of the
next hat note or beyond the excerpt. Other drums can overlap.

| Solved, dB | 15% | 30% | 40% | 50% | 60% |
| --- | ---: | ---: | ---: | ---: | ---: |
| Late mix median, recorded −22 | −28 | −23 | −22 | −22 | −22 |
| Close level absolute error | 3.71 | 3.53 | 3.62 | 3.72 | 3.86 |
| Overhead level absolute error | 4.28 | 4.19 | 4.31 | 4.39 | 4.43 |
| Mix level absolute error | 5.23 | 4.51 | 4.42 | 4.47 | 4.82 |
| Open to closed contrast error, 100 pairs | 5.5 | 6.2 | 6.7 | 7.5 | 8.8 |

Choose 30% for new and reset pad maps. It keeps more contrast
than wider openings. The 511-hit six-band comparison improves
from 3.99/4.77/4.25 to 3.95/4.58/4.21 dB close/overhead/mix,
and from 4.17/4.93/4.30 to 4.12/4.72/4.20 dB on the calibrated
model. The latter's contrast error rises from 4.6 to 4.7 dB.

In consecutive 25 ms windows, normalize the same treble band to
the ten-second mix, floor at −50 dB and average absolute errors
per track. Changing 15% to 30% reduces overall error from 4.88
to 4.44 dB solved and 5.02 to 4.42 calibrated. Both improve on
11 of 18 tracks. On the twelve tracks outside the listening round,
solved error moves from 4.53 to 4.55 and calibrated from 4.54 to
4.47. This is a compromise for note-only control. Preserve stored
travel, pre-control saves, CC4 and free plate decay. Isolated
closed hits already span a wide range across kits. The substantial
remaining differences in room response and articulation need
separate evaluation.

On the independent 23 MDB performances, the solved first and
second ten-second windows move from 2.68/3.11 to 2.67/3.09 dB
six-band error. Short-time spectral error moves from 4.37/4.76
to 4.38/4.75 dB. The ensemble effect is small.

### Studio ceiling height after the blind mix round

The listener described the room as dry and disconnected. Check the
impulse response before adding more diffusion. Send one snare pressure
impulse into the room pair, disable standing waves, bandpass at
380–12000 Hz, start at 5% peak and count samples exceeding one
standard deviation in each 10 ms window, divided by 0.31731. Average
both channels. In the first three 20 ms intervals Studio reached
0.37/0.76/0.97 versus 0.54/0.82/0.93 in the bundled wood room.
At 260–350 ms Studio had fallen 55 dB from the first 20 ms versus
34 dB in the measured room. Different sources, sizes and receivers
make this a diagnostic only. Keep the existing delay network.

Use the same drum and mic positions. Compare the original 3.2 m
ceiling to 4.5 and 6 m. Also try replacing 25, 50, 75 and 100% of
the original ceiling tile with area-weighted wood paneling and try
a wood diffuser. Less absorption increased the early treble as
well as the tail. Half paneling raised overhead treble envelope
error from 5.22 to 6.48 dB and the diffuser raised it to 11.64.
The 6 m ceiling moved the late impulse level to −40 dB. Mid and
high Eyring times went from 329/304 to 486/434 ms. The low modal
crossover moved from 104.3 to 83.9 Hz. Repeat the independent
500 ms long-image calculation for the 32 normalized placements
with the new height. Crossover power was −3.69 dB.

For isolated envelope checks use solved kits 0, 5, 7, 8 and 9,
three strengths spaced one second apart for kick, snare, middle
tom, floor tom and closed hat. Kit 6 lacks the requested tom
mapping and was excluded. Compare with ENST individual hits on
each drummer with corresponding recordings, omitting drummer 1
kick with substantial background and using drummers 2 and 3 for
closed hats. Take median levels per kit or drummer relative to
the first 25 ms, then score windows ending at 50, 100, 160, 240,
340 and 500 ms. Use fourth-order Butterworth filters, mono sums,
a −55 dB floor, equal weight per instrument and mean absolute
error over kit and drummer pairs. The room modes remain on.

| Mix error in dB | 3.2 m | 4.5 m | 6 m |
| --- | ---: | ---: | ---: |
| 350–3500 Hz | 6.33 | 6.07 | 5.22 |
| 3500–14000 Hz | 6.24 | 5.66 | 5.36 |

The higher room has costs. Closed hat treble mix error rises from
2.55 to 3.09 dB and overhead treble error across instruments from
5.22 to 5.56. Kick 35–140 Hz mix error rises from 5.95 to 6.34 dB.
On the corrected ENST replays above, 511 hat hits move from
3.95/4.58/4.21 to 3.74/4.14/4.24 dB close/overhead/mix.
On the 23 MDB songs, mean absolute error in the centred 10 ms
level envelope improves on 16 songs in each ten-second window
(5.66/5.37 to 5.60/5.31 dB). Six-band error moves from 2.67/3.09
to 2.67/3.07 and short-time spectral error from 4.38/4.75 to
4.39/4.75. The change to full performances is modest. The
closed-hat tick is still conspicuous on drummer 2 track 041.
Use Studio loft for new kits. Keep Studio and the old missing-field
defaults for saved kits. The listener heard the previous room.

### Load at the closed hi-hat stop

The first listener distinguished resting contact from firm closure.
A gap of zero previously always used the firm losses. Keep contact
geometry and the pedal velocity that creates the chick independent of
this adjustment. Reduce the clamping loss and the portion of stick
impulse transmitted to the stand as pressure falls. At rest retain
15% of that loss and 38% of the stand drive to approximate loading
by the upper cymbal itself. Fade the adjustment out quadratically
over the first tenth of travel. These are fitted fractions. The
control cannot recover a player's force in newtons from CC4. Record
pressure changes independently, including changes within a ringing
note. Existing kits without this field recall the previous firm stop.

For the closed tip, take median spectra over three velocities against
ENST 2/006 and 3/007 (five hits each), 24 Big Rusty and 16 Virtuosity
hits. Use Hann windows from 0–16, 16–43, 43–84 and 84–140 ms and
band edges of 180, 500, 1400, 1900, 3500, 5200, 7200, 9500 and
14000 Hz. Average absolute band-share errors equally across sources.
Compare levels relative to the first window, including the zero at
onset. Reference microphone distances and actual pedal loads vary.

| Pressure | Solved bands / levels, dB | Calibrated bands / levels, dB |
| --- | --- | --- |
| 100% | 2.60 / 2.71 | 3.11 / 2.79 |
| 75% | 2.53 / 2.80 | 3.04 / 2.71 |
| 50% | 2.51 / 3.27 | 3.02 / 2.88 |
| 25% | 2.51 / 4.03 | 3.07 / 3.49 |
| 0% | 2.66 / 4.96 | 3.28 / 4.33 |

Use 75% for new hats. Lighter loads help some recordings but carry
too long for others. Also tried reducing the rim collision impulse,
short-wave damping and effective contact simultaneously. Solved level
error at rest rose to 7.43 dB. Subtracting a 2–3 sample delayed
return softened the middle register on ENST but worsened agreement
with the other libraries. Leave both mechanisms alone.

Against Studio loft at full pressure the 511-hit comparison moves
from 3.74/4.14/4.24 to 3.71/4.09/4.25 dB close/overhead/mix.
In the 132 solved comparisons only the nine closed tip, pedal and
hat roll files changed. This is chiefly a new control over articulation.
A small mean spectral change is insufficient evidence of perceptual
equivalence. A separate blind listening round uses eight previously
unheard reference hits and four new ENST grooves. Those references
come from existing evaluation collections and are fresh for the
listener, not held out from engine development.

### Persistent tones on the solid splash

The listener heard a pair of prominent pitches on the analytical
splash and a narrow spray on the solved one. Starting with 003c9535f,
mute the radiated body, contact and wash separately after their
mechanical interaction. At 150–400 ms the analytical body has strong
peaks around 825 and 1550 Hz. The wash by itself peaks near 8 kHz.
The solved blank's strongest body tones have different frequencies.

Use the existing stress-driven velocity rotation for the solid
free-disc splash too. Derive the pair mask from its angular order,
skip inactive modes and leave displacement untouched. Reduce the
broad low radiation shoulder for the fixed analytical observer.
Applying the same reduction to the solved blank hurt quiet SplashL
strokes. Keep its projection. Both models now use the crash's
bending-wave travel ratio between high and low groups and a broader
upper spray with more power between 4.7 and 6.8 kHz. These are
recording fits. They do not simulate stand wobble.

Repeat the stationary partial measurement above over 24 strikes per
model. Use eight strikes each at velocities 0.35, 0.65 and 0.95 with
jitter up to 0.048, radii 0.68–0.92 and angles within 0.5 rad of
zero. In 230–1250 Hz the median stationary share falls from 84% to
33% for the free disc and stays at 33% for the solved blank. In
1250–3000 Hz it moves from 56% to 35% and 38% to 40% respectively.
The development product medians were 40% and 36%. On both models
the median 4.7–6.8 kHz share at 42–160 ms rises from about −11 to
−7.7 dB. Soft strokes still excite much less high spray than hard ones.

With the standard three velocities, mean absolute band errors in dB
use the pooled edge comparison for products and the three-strength
comparison including the envelope for the two kit splashes.

| Recording | Analytical before → after | Solved before → after |
| --- | --- | --- |
| Development products | 4.25 → 2.75 | 2.69 → 2.45 |
| Reserved products | 4.77 → 3.68 | 3.06 → 3.19 |
| CrocellKit SplashL | 2.96 → 2.82 | 2.43 → 2.66 |
| CrocellKit SplashR | 3.71 → 3.25 | 3.28 → 2.92 |

The solved result is mixed, especially the soft SplashL hit.
At 400–770 ms the strongest 24 Hz window in the analytical render
drops from −7 to −11 dB relative to 0–11.4 kHz. The kit median is
−12 dB. A 1.55 kHz peak remains. In the solved full kit, compare
600 ms from each of ten MDB FreeJazz and FusionJazz splash annotations
with the corresponding recorded drum stems. Average absolute relative
power error over six bands (30, 100, 320, 850, 2100, 5500, 12000 Hz)
moves only from 3.82 to 3.80 dB. All three FusionJazz windows worsen
slightly. No perceptual conclusion follows from the mix comparison.

### China flange and late shimmer

The first listening quiz paired a 0.40 solved hit with CrocellKit
10-ChinaL, about 7 dB below the strongest take by first-half-second
RMS. This was a mismatch in likely effort. The quiz used a subset
of takes and sorted filenames lexically. Its soft, middle and hard
comparisons cannot establish velocity dependence. The listener
identified a single surviving pitch. Check that separately across
strengths and positions.

Against d952ddd58, keep the oscillator decay times and bright-band
lifetime. Reduce the slow wash's small-signal loss and use the
existing motion-dependent edge scattering to shed more energy while
the plate flexes strongly. Scale the additional rate with lip height
and inverse bending travel time. Blend into the previous vented
response as the solved sheet opens. Reduce long-wave projection,
especially on the analytical flange, and move more of the second
wash band onto the fast envelope. These are broadband fits. An
experiment with a single longer wash time left the loud tail too
strong. Cutting the long mode lifetimes also weakened the remaining
pitches on quiet strokes too much.

Repeat the 24-hit splash variation with radii 0.63–0.87. Use a Hann
window from 1.0 to 1.6 s, 24 kHz audio, 1 Hz FFT spacing and the
strongest contiguous 24 Hz relative to 0–11.4 kHz power. Medians
across 18 development and five reserved China product recordings
were −10.3 and −11.7 dB. Both CrocellKit instruments were near
−10.5 dB. They differ strongly in sustain. Relative to 100–320 ms,
the later window is down 19.8 dB on ChinaL and 12.5 dB on ChinaR.

| Model | Peak share before → after | Quiet eight | Relative level |
| --- | --- | --- | --- |
| Analytical | −5.5 → −9.6 dB | −4.9 → −7.2 dB | −20.4 → −21.1 dB |
| Solved | −10.2 → −11.4 dB | −6.0 → −8.1 dB | −24.2 → −21.2 dB |

Across all 15 MDB China annotations, the same 600 ms six-band mix
comparison used for splash moves from 3.76 to 3.74 dB. Use the
standard kit for ModalJazz here because its compact jazz layout
substitutes a crash. The seven FusionJazz windows all get slightly
worse. This supports only a small change in mixed spectral balance.

On three standard velocities, pooled six-band error against the
development products improves from 3.41 to 2.67 dB analytical and
1.88 to 1.82 dB solved. On reserved products it improves from 4.25
to 3.72 dB analytical but worsens from 2.46 to 2.66 dB solved.
Against the isolated kit selection it improves from 3.08 to 2.38
and 2.57 to 2.37 dB respectively. The default is still brighter
and shorter than ChinaR, and some quiet hits still have too distinct
a tone. Across 132 exported comparisons per model, only China and
its hand choke changed. These revisions still need a listening check.

### Second listening round and kick pressure

One listener identified the recording in eight of eight isolated
comparisons and three of four ENST grooves. The listener reported
room sound or noise as cues on the closed hat and ride bow and
described one correctly identified groove as effectively a tie.
These repeated instrument categories and the differing capture
chains limit what the score can say about synthesis alone. The
strongest recurring cues were the pedal chick, ride bell tail, snare
wire texture and kick impact. The deck predates this kick revision.

The kick is already strong below 85 Hz. On the medium rebound strike
the 85–120 Hz band falls to −23 dB at 95–155 ms against −12 dB on
the DRSKit median. Values here use third-order Butterworth bands
relative to broadband mean square over the first 120 ms. Resolve the
two diametric modes on the same local velocity scale, keeping their
distant cancellation and unequal head participation. Let them decay
more slowly than the cavity compression mode. Extend the first
concentric overtone slightly too. The close mic already gets the tip
texture through the direct detail path, so reduce the additional
patch contribution. The new 85–120 Hz figure is −20 dB. In the first
16 ms the 4.2–10.2 kHz band falls from −33 to −36 dB against −40 dB.
These are partial improvements. The note still sounds too exposed
after impact, especially with a held beater.

Repeat the paired kick study above with 24 varied strokes per
articulation, relative levels and six band shares over five windows.
Also split the old low band at 85 Hz and move the 115 Hz boundary
to 120 Hz to expose a missing upper bass response.

| Mean absolute error, dB | a2f6091fa | Revised |
| --- | ---: | ---: |
| Beater side | 4.86 | 4.78 |
| Opposite side | 4.89 | 4.83 |
| Beater, finer bass bands | 5.05 | 4.93 |
| Opposite, finer bass bands | 5.75 | 5.50 |
| DRSKit beater, finer bass bands | 3.96 | 3.49 |

Across the first 20 seconds of 23 MDB performances, select 516
kick annotations clear of another kick by 220 ms. Compare six
25–120 Hz time windows and one 120–320 Hz level against the first
120 ms of bass. Raising the tension glide coefficient to 150 and
the compression branch gain to 1.4 together with the head changes
and a global click reduction raised mean absolute error from 4.055
to 4.199 dB. Retain the original glide and compression branch and
reduce only the extra local click. Error is effectively flat at
4.045 dB. The 20–40 ms error falls from 2.70 to 2.45 dB and the
upper band from 5.94 to 5.70 dB, but 70–100 ms rises from 4.11 to
4.28 dB. Full-mix six-band error rises slightly from 2.67 to 2.70
and 3.06 to 3.13 dB on consecutive ten-second excerpts. Keep the
change for the close pressure improvement. There is no evidence
of a general full-kit improvement or a new blind pass yet.

Of 132 solved-kit comparison renders, all were finite and only the
six kick files changed relative to a2f6091fa.

### Pedal hi-hat after the second listening round

The listener heard two layers, a pitched thump and a shaker. Foot
motion now drives the linkage while each delayed rim collision
returns a reaction to the clutch. The low compression mode loses
energy faster. A separate, short radial air resonance builds with
the closing rim, sharing the turbulent excitation with the wash.
Estimate its frequency as c times the radial root divided by the
circumference. Interpolating from 3.832 to 2.405 with rim leakage
approximates rigid and pressure-release boundaries. The 15 ms
decay, clutch transfer and wash levels are fitted. This does not
resolve airflow through individual openings.

A stronger low compression impulse swamped the first 10 ms of
unfiltered output and failed the existing buildup test. Keep the
original impulse strength. Driving the travelling wave network
hard at contact pushed the high-band peak forward from 26 to
about 4 ms and raised its peak absolute autocorrelation over
2–19 ms to about 0.33 (recordings 0.15–0.17). Discard that variant.
The retained response still decorrelates quickly at 0.11.

Compare the three standard velocities against ten CrocellKit hits
on two mics, five Big Rusty layers and 46 distinct cached Paiste
demo sources. All were available during adjustment. Take medians
within each set and compare energy shares in seven bands split
at 130, 350, 700, 1500, 3500 and 7500 Hz, at 24 kHz over roughly
half a second. For timing, measure the same bands from 30 Hz to
11.5 kHz with third-order Butterworth filters in windows bounded
by 0, 7, 17, 30, 45, 72, 115 and 180 ms. Normalize to first-90-ms
broadband power and floor at −35 dB. Entries are mean absolute
errors in dB before and after.

| Recording | Solved spectrum | Solved time and band | Analytical spectrum | Analytical time and band |
| --- | ---: | ---: | ---: | ---: |
| CrocellKit close | 3.34 → 2.90 | 3.76 → 3.96 | 3.91 → 3.35 | 5.11 → 4.75 |
| CrocellKit overhead | 4.29 → 3.06 | 5.65 → 5.73 | 5.01 → 4.14 | 7.47 → 7.08 |
| Big Rusty | 2.87 → 0.53 | 3.29 → 2.82 | 3.56 → 1.47 | 4.67 → 3.59 |
| Paiste | 5.22 → 3.39 | 4.71 → 4.11 | 5.92 → 4.26 | 6.04 → 4.70 |

Above 1.5 kHz, divide integrated power by peak 2 ms mean power.
Solved equivalent duration rises from 17.6 to 21.9 ms, compared
with 21.7 ms close and 27.8 ms overhead on CrocellKit. The peak
still arrives around 26 ms. CrocellKit's time evolution remains
a weak point, despite closer overall spectra.

The first 20 seconds of BebopJazz, CoolJazz, LatinJazz, ModalJazz
and SwingJazz contain 93 MDB pedal annotations. Across consecutive
ten-second mixes, six-band error stays at 2.47 dB then increases
from 4.05 to 4.11 dB. Averaging across individual 10 ms windows
with a −30 dB floor gives 5.11 → 5.10 and 5.83 → 5.83 dB. The
isolated improvement has no clear full-mix advantage. The human
listening round predates these changes.

All 132 solved comparison renders were finite. Only the three
pedal closures changed relative to 156890b76.

### Local vibration of the ride bell after round two

The listener singled out a synthetic, modulated decay. I isolated
the contributions on the loud solved bell from the quiz. With
the same modal motion and incoming impulses, the travelling-wave
returns alone were within 1 dB of the complete 720–1130 ms output.
The plate alone was 11 dB down and the short contact waves 37 dB
down. These signals sum coherently, so the figures do not partition
energy. Removing the returns left a thin tone. Stopping their motion
made the 1.3–1.8 s tail 6 dB louder and left a conspicuous 1478 Hz line.

The original upper contact bands start at 5.5 kHz. On solved rides
keep four additional local branches below that, selected from unused
smooth-blank modes by the same radiated power and radial patch
criterion. The boundaries are 980, 1820, 2650, 3450 and 5500 Hz.
Like the higher branches these are reduced contact resonances. They
use the stock geometry and surface finish and approximate the group
radiation and decay. They do not resolve each hole or feed motion
back into the stick. The main 48 families still handle those forces.
The new branches take drive away from the extended return and upper
spray on each cup contact. Bow hits keep existing cup motion alive
without supplying another impulse. Flat rides, hats and analytical
plates retain their previous response.

Compare the same five-window level, band and peak errors as for the
earlier ride study. Values are mean absolute errors in dB against the
median for each recording set. The 24-hit check varies position,
angle and speed across three velocity groups, spaced three seconds
apart. The extra eight-branch experiment used paired local resonances
and the same nominal drive coefficients as the four-branch trial,
with each pair sharing power. Both exploratory variants also lowered
the initial accent. The final mix restores that accent.

| Solved bell | Paiste 14 | Paiste 4 | Virtuosity 6 | CrocellKit 7 |
| --- | ---: | ---: | ---: | ---: |
| Previous, three strikes | 1.76 | 1.73 | 2.71 | 3.85 |
| Reduced returns and tip alone | 1.77 | 1.80 | 2.58 | 2.78 |
| Eight local branches | 2.17 | 2.42 | 2.46 | 2.12 |
| Four local branches | 2.05 | 2.08 | 2.49 | 1.93 |
| Final, three strikes | 1.80 | 1.60 | 2.56 | 2.24 |
| Previous, 24 varied strikes | 1.67 | 1.79 | 2.30 | 3.90 |
| Final, 24 varied strikes | 1.73 | 1.62 | 2.39 | 2.49 |

In the standard three strokes the median strongest line at 720–1130
ms moves from 1109 to 2088 Hz. Virtuosity gives 2061 Hz, CrocellKit
2259 Hz and the two Paiste groups 982 and 1627 Hz. This is a
compromise across different instruments. The strongest initial peak
remains near 6 kHz. The first 112.5 ms of the bell averages 1.47–3.43
dB above the matching bow strike by velocity, previously 2.04–3.13 dB.

Replay the 16 MDB bell annotations in FreeJazz, Shadows and FusionJazz
with their preceding performance intact. Compare four band shares
between 100 Hz and 11 kHz in each mono kit mix. Across the first
100 ms error moves from 4.15 to 4.14 dB, at 100–280 ms from 3.38
to 3.44 dB and at 280–550 ms from 2.89 to 2.78 dB. FreeJazz improves
in all three windows and Shadows regresses in all three. Hits
overlap and the sample is small. These recordings informed the work,
and no new blind result is available.

Of 132 solved comparison files, only the six bell and bell roll
renders changed from a5defc79a. At medium strength, the last three
315 ms intervals of the roll still average −48.0 dBFS. In the
7–8.8 s window after the sequence starts, the residual ring drops
from −76.3 to −79.2 dBFS.

### Resolving the first snare wire return

In the second listening round the model sounded like noise added to a
tight head. Its wires were already bright. In the first 100 ms the
3–10.3 kHz share of bottom-mic power was −7.5 dB, versus −11.2, −9.3 and
−13.3 dB on DRSKit, CrocellKit and Big Rusty. The larger discrepancy
was how little the frequency bands rose and fell together.

Use 29, 98 and 40 paired hits respectively and 24 Studio strikes around
30% radius. Align both mics to the first top-mic crossing at 9% of the
early peak after a 45 Hz high pass. At 24 kHz, measure 1 ms power in
1.3–3.5 and 4.8–10 kHz over 18–80 ms. Divide each series by its centered
nine-frame moving average with zero padding. Correlate the series within
each strike, then take the median. Also measure the standard deviation
of similarly normalized 2.2–10 kHz power and the first half-millisecond
bin above 10% of peak 3–10.3 kHz power.

| Underside mic | Band correlation | Power variation | Onset (ms) |
| --- | ---: | ---: | ---: |
| DRSKit | 0.30 | 0.54 | 11.5 |
| CrocellKit | 0.25 | 0.48 | 11 |
| Big Rusty | 0.49 | 0.67 | 14.5 |
| 4a2c03181 | 0.01 | 0.40 | 10.5 |
| First return | 0.28 | 0.56 | 12.25 |

Route 42% of the short burst power through a distinct first return.
Approximate the centre-to-anchor round trip with diameter divided by
transverse wave speed. The short smoothing time and fraction are fits.
Retain the slower diffuse tail and the immediate reaction of all four
lanes. Returning every burst intact exaggerated the variation to 1.37.
A fixed 2,048-sample ring schedules arrivals before a subsequent retune.
This is a power model for unresolved turns, with no extra mechanical
drive. The cavity and local capsule share the contact events but sample
different combinations of fine coil motion. Keep both projections on
the same noise clock.

The median 3–10.3 kHz share fell to −8.2 dB. For the five-band envelope
comparison through 300 ms, grouped by velocity thirds, mean absolute
error moved from 3.31 to 3.26 dB above and 4.34 to 4.04 dB below.
Top-mic Big Rusty error rose from 3.29 to 3.52 dB. In separate ablations
the strongest absolute cross-correlation of 3–10.3 kHz between direct
capsules within ±6.7 ms fell from 0.64 with the same coil drive to 0.17
with separate projections (recorded 0.13–0.15). With reflections the
modeled peak is still 0.55 at a lag of 88 samples, dominated by the
floor return. Review opposite-face screening separately.

Replaying 23 MDB Drums tracks in two successive ten-second windows
gave six-band errors of 2.71 → 2.78 and 3.14 → 3.22 dB. Time-resolved
errors moved by at most 0.02 dB. Reducing all snare shell radiation
improved some isolated hits but further weakened the middle of the
snare in context, so leave that path unchanged. The change targets
rattle timing. It does not establish improved blind identification.
Of 132 comparison renders only the 24 wire-enabled snare files changed.

### Separating the shoulder crack from the head in a rimshot

The round-two listener described one end of a continuum as nearly
rim alone and the other as unusually head-heavy. Retain the classic
48% contact position. Resolve the initial balance and the later ring
separately. Simply reducing all five hoop impulses weakened the lower
pair alongside the stick and increased envelope error on CrocellKit.

Use tip-to-rim span to interpolate the fitted response. The classic
stroke reinforces the low pair briefly while reducing the initial
shaft flex and broadband crack. The adjustment fades for the longer
span of a deep hit and for glancing shots that barely load the head.
The span limits use the same 95 and 150 mm scales as taper and bearing.
The weights are effective acoustic fits. They do not change contact
momentum or add a second head strike.

Compare 12 CrocellKit top-mic rimshots and drummer 3's five ENST
rimshots (047, snare channel) with 24 Studio hits at 48% radius, three
velocity groups and angles within ±0.5 radians. Keep the same five
envelope bands and time bins through 300 ms as the wire check. Compare
median 110–500 Hz power relative to 1.2–7 kHz in each Hann window.

| Source | 0–10 ms | 10–30 ms | 30–80 ms | 80–180 ms |
| --- | ---: | ---: | ---: | ---: |
| CrocellKit | 15.3 | 12.4 | 6.9 | 13.2 |
| ENST | 10.5 | 10.3 | 6.4 | 6.7 |
| b0fe6ec4b | 5.4 | 8.0 | 9.2 | 7.1 |
| Revised | 13.7 | 10.5 | 6.1 | 3.9 |

Envelope error fell from 4.80 to 3.59 dB against CrocellKit and from
2.58 to 2.24 dB against ENST. The upper tail still stands out after
80 ms. Stronger damping of the low pair improved aggregate ENST error
but left too little head at 30–80 ms. At 10% radius the four ratios
are unchanged. At 80% radius the ping still leads by 2.8 dB in the
first 10 ms. The recordings do not establish the actual tip positions.

### A floor return through the snare

The Studio snare has an underside-to-floor-to-top-capsule path of
189.65 samples at 48 kHz. Subtracting the near underside arrival predicts
the observed 88-sample lag at 24 kHz. The final ray crosses the batter.
Previously the capsule heard this bright image even through the head.

For first and second order images at external close capsules on double
headed drums, intersect the last segment with the local head plane. For
an intersection inside the rim, project the remaining radial clearance
normal to the ray and estimate the extra distance around that edge.
This uses the Fresnel path-difference idea from
[Lamancusa, section 10.3.6](https://www.angelofarina.it/Public/Acoustics-Course/Penn-State-Course/10_osp.pdf#page=15).
Our finite-head loss is an approximation. For excess distance d and
wavelength λ use N = 2d/λ and amplitude 1/√(1 + 20 N q), where
q = (2πr/λ)² / (1 + (2πr/λ)²). This approaches unity at grazing
clearance and for acoustically small heads. It keeps the specular
delay and three material bands. It omits phase around the rim, port
openings, membrane transmission resonances and intervening instruments.
It does not filter direct pickup, direct spill, internal capsules,
overheads, room pairs or mechanical coupling.

The inspector and renderer share this path gain before image ranking.
Apply it to incoming floor spill as well. Invalidate those receiver paths
when a double headed drum changes dimensions or loses its second head,
even if the receiving capsule stays put. No new per-sample calculation.

For the paired snare strikes above, measure median peak absolute
normalized cross-correlation over ±160 samples after filtering both mics
at 3–10.3 kHz, 24 kHz sample rate. Compare three windows in milliseconds.

| Pair | 18–80 | 80–180 | 180–260 |
| --- | ---: | ---: | ---: |
| DRSKit | 0.13 | 0.14 | 0.13 |
| CrocellKit | 0.14 | 0.14 | 0.12 |
| Big Rusty | 0.15 | 0.14 | 0.13 |
| Unscreened | 0.55 | 0.55 | 0.52 |
| Screened | 0.21 | 0.23 | 0.21 |

The strongest return is still too coherent. Doubling the loss coefficient
gave 0.18 in the first window but did not improve average envelope error.
At 200–1,200 Hz the first window stayed at 0.87, above the recorded
0.36–0.71. This may involve shared head motion or close pickup.

On three fixed strike strengths the five-band envelope errors through
300 ms for DRSKit, CrocellKit and Big Rusty changed from 2.39, 3.75 and
3.59 dB to 2.23, 3.42 and 3.85 dB respectively. CrocellKit rimshot
error fell from 3.64 to 3.41 dB. Big Rusty brushes regressed by 0.13 dB.
In 132 isolated renders, 54 changed and the largest overall level change
was 0.37 dB. Across 23 MDB Drums tracks, six-band errors rose
from 2.78 to 2.79 and 3.22 to 3.24 dB on the first and second ten
seconds respectively. Mean time-resolved band error stayed at 4.44
and 4.83 dB. Keep the correction for the clearer separation of the
two close signals. There is no measured overall mix improvement.

In the hat-to-snare spill impulse test the padded floor reflects 57%
of tile energy. The second sample alone grows in magnitude from
0.000169 to 0.000213 as signed plate bands cancel differently. Check
timing, initial attenuation and the energy of the entire isolated
reflection while keeping the zero-bleed assertion.

### Third blind round and ride microphone matching

The third round used 56e4162d4. The listener identified 6/8 isolated
recordings and 3/4 grooves. Both missed isolated pairs were kicks.
In both cases the listener described the recording as more muffled.
The simulated kick was also called dull in one groove. These results
do not support a global change in kick brightness. Several correct
selections were guesses. The clips changed between rounds and there
was one listener, so the scores cannot establish a trend.

Both ride pairs compared Virtuosity overheads with simulated close
mics. In particular the listener described the simulated bell as too
closely miked. The bow recording had identifiable background noise.
Use the new oh_ride and oh_bell files from render_drum_comparisons
for overhead references. Keep ride and bell for spot references.
Earlier hi-hat pairs used the same mixed perspectives, so oh_closed
and oh_open now accompany closed and open. All use the average of
left and right. Matching the bus still leaves different instruments,
rooms and recording chains.

Compare the two earliest windows of the ride analysis (10–100 and
115–285 ms) with Virtuosity overheads at layers 2 and 3. Average
absolute error over the nine measures per window, including the
normalized zero level in the first window. This excludes the
unrecorded late tails of the shortest closed hat takes.

| Target | Takes | Close (dB) | Overhead (dB) |
| --- | ---: | ---: | ---: |
| Closed hi-hat | 8 | 2.59 | 2.53 |
| Open hi-hat | 6 | 1.37 | 1.33 |
| Ride bow | 8 | 0.99 | 1.19 |
| Ride bell | 6 | 1.85 | 1.78 |

Choose the reference perspective before evaluating a candidate.
Selecting the better score afterwards would favour the close bow
despite the reference being recorded overhead.

For the quiz bell, align at 9% of the early high-passed peak and
analyze the original 48 kHz signal. The crest factor covers the
first 100 ms. Band figures are shares of total power in a Hann window
from 10 to 100 ms. The overhead rerender uses the same solved plate
and strike as the original close signal.

| Bell | Crest factor | 5–10.5 kHz | 10.5–22 kHz |
| --- | ---: | ---: | ---: |
| Virtuosity layer 2 take 1 | 20.3 dB | −4.9 dB | −6.2 dB |
| Solved close, velocity 0.4 | 17.0 dB | −4.0 dB | −11.1 dB |
| Solved overhead, velocity 0.4 | 18.1 dB | −4.8 dB | −10.9 dB |

Across all three standard velocities the median 5–12 kHz power
relative to the lower band in a 24 kHz analysis fell from +2.8 dB
to +0.3 dB with overheads. The soft strike alone had a much smaller
difference. The recording actually has more energy above 10.5 kHz
after the attack. A lower treble shelf or general compression would
not directly address the difference.

I tested reducing the load on short cup waves with the same rational
rolloff used for the resolved tip, at half its cutoff, and reducing
the extra prompt accent from 22% to 12%. Mean absolute errors in the
previous bell study's four columns changed from 1.80/1.60/2.56/2.24
to 1.77/1.55/2.36/2.37 dB. With 24 varied strikes they changed from
1.73/1.62/2.39/2.49 to 1.74/1.60/2.34/2.61 dB. Stronger attenuation
could leave the hardest bell quieter than the bow. Moving the last
short-wave band from 8.65–10.5 to 11.85–14.1 kHz also worsened both
Paiste groups and did little for the missing high-frequency tail.
None of these experimental changes are active in playback.

The new closed-hat pair reveals a concentration of energy that survives
mic matching. At 170–280 ms, the strongest 100 Hz within 1.2–3.2 kHz
accounts for −12.5 dB of total window power in the overhead sum and
−14.2 dB close, against −22.9 dB for Virtuosity and −21.1 dB for
DRSKit (eight overhead takes each). Medians on the simulated left and
right channels separately are −13.8 and −14.1 dB. The strongest region
is near 1.34 kHz on the left and 2.81 kHz on the right. Summing favours
the lower region but the narrow peaks remain measurable on
both sides.

Muting only the unfiltered travelling-wave return reduced absolute
energy in 1.25–1.35 kHz by 7.1 dB and overall window energy by 4.0 dB
in a separate probe aligned at a fixed amplitude threshold. Muting
only the filtered return raised that band by 0.6 dB. The contributions
interfere. Removing the return would change the decay substantially
and leave much of the relative peak. The source of that concentration
still needs investigation.

### Closed hi-hat travelling waves under rim contact

A stick can load the rims together while exciting both return paths.
At launch, subtract the previously accumulated part of the existing
smoothed spray in proportion to the contact still carried by that
stroke. With smoothing coefficient 0.38, full contact removes 0.62
times the previous smoother value. The fresh noise sample keeps its
original weight. This biases the unresolved excitation toward shorter
waves without modifying the decay network, pedal burst, resolved
modes or waves already travelling around the plates. The mapping from
temporal correlation to wave length is approximate. It cannot describe
individual points of contact along the two rims.

The fixed probe uses radius 0.64 and velocities 0.40, 0.73 and 1.00.
The variation probe plays 24 successive hits two thirds of a second
apart with seed 123456, eight each near 0.35, 0.65 and 0.95, varying
velocity by up to 0.048, radius by 0.12 and angle by 0.5 radians.
Compare overheads with Virtuosity and DRSKit (eight each) and ENST
drummers 2 and 3 (006 and 007, five each). Include the corresponding
two ENST close channels against the spot output. These six groups
share some performances and have equal weight.

Align 24 kHz mono at 9% of the initial high-passed peak. For intervals
bounded by 0, 10, 45, 90, 170 and 280 ms measure level relative to the
first interval, five Hann spectral power fractions divided at 1.2,
3.2, 5.2 and 7.8 kHz through 11.2 kHz, and the strongest 100 Hz
fraction within 1.2–3.2 kHz. Take medians over strikes before averaging
absolute differences in dB. The combined score includes the zero
reference level. The peak column isolates the last feature across all
five intervals.

| Closed hat | Combined before | After | Peak before | After |
| --- | ---: | ---: | ---: | ---: |
| Fixed, solved | 2.76 | 2.50 | 4.49 | 3.27 |
| Varied, solved | 2.67 | 2.42 | 4.05 | 3.12 |
| Varied, analytical | 2.86 | 2.60 | 4.88 | 3.77 |

The fixed overhead peak at 170–280 ms went from −12.5 to −14.8 dB
and the spot from −14.2 to −15.4 dB. ENST overheads measure −14.1
and −16.0 dB. The drummer 2 overhead error increased from 2.57 to
2.73 dB across the full probe. The other five groups improved.
The two sample libraries still have less pronounced narrow peaks.

In 18 ENST grooves, 511 separated hat events scored over 0–15, 15–55
and 55–125 ms give spot, overhead and mix errors of 3.72/4.13/4.27
before and 3.73/4.17/4.27 dB after (relative level, six spectral
fractions and strongest 50 Hz fraction). Fully rejecting steady drive
at contact gave 3.74/4.22/4.28 dB and was discarded. Across the 149
closed strokes following another closed stroke, median spot level in
the final interval remains too high at −11.3 dB versus −11.5 before
and −17.7 recorded. The change addresses the narrow ring only.

On 23 MDB Drums mixes, six-band error rose from 2.79 to 2.81 dB in
the first ten seconds and from 3.24 to 3.26 in the next ten. The
10 ms spectral errors held at 4.44 and 4.83 dB to two decimals.
These comparisons do not establish a listener preference in context.

All 144 solved comparison renders were finite and non-silent. The 126
unchanged files include the pedal-only hits, fully open hats and all
other instruments. The 18 changed files cover closed and partially
open stick strikes and rolls. Total spot energy rose by 0.43–0.49 dB
closed and at most 0.03 dB at the other sampled apertures.

### Seated and tightly pressed hi-hats

Repeated closed hits in the 18 ENST excerpts sounded more like a
sustained spray than the short, hard tick on several recordings.
Of the 149 closed hits after another closed hit, 64 had no other
instrument annotated from 75 ms before to 125 ms after. On those
64, median level at 55–125 ms relative to 0–15 ms measured −19.6 dB
recorded and −13.9 simulated. Zero bleed took it to −14.7 dB.
Removing reflections and mechanical coupling as well gave −14.6.
Above 5.5 kHz through 15 kHz the same four readings were −21.2,
−11.6, −11.6 and −11.9 dB. The difference survives isolation.

Removing continued rim excitation from the travelling waves helped
the decay but lost too much brightness during the first 55 ms.
Increasing the prompt accent only on the close mic did little for
the overheads. Shortening all closed hits worsened the previous
six-group comparison from 2.50 to 3.25 dB even at just 0.00026
extra loss per sample. The recordings cover different pressures.

Use the Big Rusty close mic to separate those conditions. For tip
strikes use all 32 tight, 24 closed and 24 loosely closed takes,
excluding the shoulder files. Align at 9% of the initial band-limited
peak, then find the end of the last 5 ms block within 20 dB of the
initial peak block, searching 300 ms. Compare the 24 varied strikes
described above. This is a duration estimate, not a fitted room decay.
Crest uses peak amplitude over the 300 ms clip and RMS over 100 ms.

| Tip condition | Recorded duration | Solved before / after | Analytical before / after |
| --- | ---: | ---: | ---: |
| Tight, 100% | 65 ms | 110 / 75 ms | 102.5 / 80 ms |
| Closed, 75% | 135 ms | 120 / 120 ms | 115 / 115 ms |
| Loose, 0% | 265 ms | 177.5 / 177.5 ms | 167.5 / 167.5 ms |

The tight solved median crest moved from 15.0 to 21.2 dB, matching
the measured median. A more aggressive accent reached 23.8 dB.
For windows bounded by 0, 15, 35, 55, 85, 125 and 180 ms, compare
median levels relative to the first window over the remaining five.
Mean absolute tight envelope error fell from 5.57 to 3.49 dB solved
and 5.10 to 3.69 dB analytical. The first 35 ms still decay too
slowly and the 125–180 ms tail now falls too far.

Above the ordinary seated position, route more of each new stick
impulse into the short tip sound and dissipate residual short waves
more rapidly. The extra pressure has the same aperture dependence as
the existing unloading model. The threshold and gains are fits,
independent of pedal velocity. Pressing on a ringing pair can damp
it but cannot retroactively brighten a previous impact. Stored
pressures above 75% now sound tighter, including the firm fallback
in kits predating the pressure control. All 18 default-pressure
grooves matched byte for byte. Light closure still lacks sustain.

At 100% pressure the 149 repeated closed strokes moved from −12.5
to −15.7 dB against −17.7 dB recorded. On the 64 isolated by
annotation, treble moved from −13.0 to −18.0 dB. Across all 511
events the combined close, overhead and mix errors increased from
3.77/4.22/4.27 to 3.81/4.32/4.30 dB. Actual pressures are unknown.
The 23 MDB tracks at firm pressure show little mix change. The
10 ms spectral error moved from 4.41/4.81 to 4.38/4.78 dB across
the two windows, six-band error stayed at 2.81/3.29 dB and crest
error rose from 3.41/3.12 to 3.55/3.14 dB.

As a check after selecting the fit, take four other stick excerpts per
ENST drummer with many closed hits in the first ten seconds and known
event labels. Use 079/080/082/083, 071/095/098/124 and 096/112/115/156
respectively. Exclude these from the pressure sweep. Stroke times and
velocity estimates come from annotations and local mic levels, with
30% travel for open hits. These are additional performances from the
same drummers. Among 410 repeated closed strokes the median tail was
−18.3 dB recorded, −12.2 prior firm and −14.7 new firm. Mean absolute
tail error went from 7.0 to 5.3 dB. Treble tail error fell from 12.4
to 8.8 dB. Drummer 1 still shows a large gap at −16.3 versus −28.0 dB.
Across all 469 selected hat events, close/overhead/mix errors went
from 4.59/4.64/5.15 to 4.55/4.67/5.07 dB. The groove tests cannot
identify a unique pedal load for a recording. All 144 default solved
comparison files remained byte-identical.

### Resting a stick across the snare

In ENST drummer 1, phrase 080, the Studio cross-stick sounded like the
same hollow pop at every accent. Estimating stroke strength from the
snare track left the pitch exposed. A side strike used to choke the
whole drum, clearing the wires and multiplying all modal amplitudes by
0.984 per sample during the initial hand contact. Raising the impulse
at the wire anchors alone from zero to the full rimshot coefficient
changed the median 6–12 kHz tail share by only 0.1 dB.

The tip now excites the batter fundamental through both coupled modes.
Approximate the off-centre hoop load as a rocking impulse on the lower
head, oriented along the strike diameter. Apply drag to the projected
batter velocity for the existing roughly 29 ms contact window. This
preserves instantaneous velocity perpendicular to that projection and
allows the films to keep exchanging energy through the cavity. The
wires retain their state across hits. The hand no longer suppresses the
oval shell resonance, so it needs a much smaller initial velocity.
Hoop, shell, tip and rocking amplitudes and the amount of drag are
recording fits. The model still lacks an explicit moving palm or a
flexible shaft in sustained contact with the rim.

Compare f02771ab3 with the revision at 48 kHz on the Studio top spot,
isolated from spill and coupling. Play eight hits per velocity (0.35,
0.65 and 0.95 with ±0.048 spread), angles within ±0.5 rad, 2/3 second
apart on one running kit. Align at 4.5% of the early peak. Correlation
uses the 18–80 ms lag test above. The two spectral columns give shares
of total energy in that same Hann-windowed interval. Peak time uses
the strongest half-millisecond bin in the first 18 ms. Report medians.

| Source | Hits | Peak ms | Correlation | 700–1500 Hz dB | 6–12 kHz dB |
|---|---:|---:|---:|---:|---:|
| Virtuosity | 16 | 2.25 | 0.260 | −5.2 | −9.5 |
| Big Rusty | 16 | 2.25 | 0.305 | −4.8 | −18.5 |
| Studio before | 24 | 1.25 | 0.416 | −1.9 | −20.5 |
| Studio revised | 24 | 1.75 | 0.298 | −4.1 | −16.8 |
| Virtuosity wires off | 10 | 2.25 | 0.365 | −3.1 | −24.9 |
| Studio off before | 24 | 1.00 | 0.416 | −1.7 | −21.0 |
| Studio off revised | 24 | 1.75 | 0.383 | −2.3 | −18.4 |

As a separate check compare the median envelope in six consecutive
intervals bounded by 0/5/15/35/70/125/190 ms relative to the first
20 ms, plus spectral shares in bands bounded by 0/350/700/1500/3000/
6000/12000 Hz and the strongest approximately 64 Hz band in each of
0–15 and 18–80 ms. Mean absolute difference over these 20 dB values
fell from 2.89 to 2.33 against Virtuosity, 3.53 to 2.92 against Big
Rusty and 2.32 to 2.18 against Virtuosity with wires off. Two ENST
isolated groups checked after fitting (1/029 and 3/048, four and five
hits) went from 2.74 to 2.38 and 3.08 to 2.81 dB. Their peaks are
later at 6.75 and 4.75 ms. The revised wire contrast in the top octave
is still much smaller than in Virtuosity.

Use 88 cross-sticks with at least 125 ms remaining in the first ten
seconds of ENST 1/079,080,082,083, 2/124 and 3/096,115. Estimate accents
from the first 42 ms at 300–3000 Hz relative to the phrase's 85th
percentile, raised to 0.62 and limited to 0.34–1.14. For the same two
renders use 0–18 and 18–80 ms spectral shares below 12 kHz, split at
110/350/700/950/1400/1800/3000/6000/12000 Hz, excluding the lowest
110 Hz from scoring. Mean absolute dB error for snare, overhead and
mix went from 4.08/5.07/4.78 to 3.55/5.18/4.50. The overhead comparison
worsened slightly. MDB Country1 and Reggae (wires off) together showed
little change in six-band 10 ms mix error over two successive 10 s
windows, 3.29/3.14 to 3.30/3.14 dB. These are different instruments
and mic setups. Lower errors do not establish a blind listening result.
Of the 144 solved comparison renders, only the three cross-stick WAVs
changed. All remained finite, non-silent and within full scale.

### Separating the ride bell from the generic stick attack

The third-round bell was still quite sharp in a matched overhead
comparison. Two paths used the same random sample. The local tip
already fed the bell ping, while the generic attack fed a filtered
copy into the wash. On the soft overhead hit, muting everything
except the ping left the 1.2–1.95 kHz band in the first 7 ms only
4.6 dB below the complete signal. The filtered detail and return
together were 5.7 dB down. These components are correlated.

Exclude the solved cup's share of each contact from the generic
attack. Use the admitted impulse after saturation and decay it with
the attack. This preserves the bow contribution through simultaneous
contacts. The existing radial and perforation weighting gives a
continuous transition. No new ringing modes or output EQ are involved.

Compare d194f9898 and the revision with 24 hits three seconds apart
on a running solved Studio ride. Use the cross-stick velocity and
angle spreads above and radii 0–0.24. Compare medians. At 48 kHz
use the 100 ms crest factor and three Hann-windowed power shares
(1–2, 5–10.5 and 10.5–22 kHz) in each of 0–10, 10–100 and 100–280 ms.
Align at 9% of the early peak as above. The last column repeats the
five-window comparison out to 1.8 s. Use overheads for Virtuosity
and the close bus for the others. Entries are mean absolute errors
in dB, before and after. All groups informed this investigation.

| Reference | 48 kHz onset | Five windows |
| --- | ---: | ---: |
| Paiste 14 | 3.82 → 3.64 | 1.73 → 1.73 |
| Paiste 4 | 1.99 → 1.80 | 1.62 → 1.60 |
| Virtuosity layer 2 (both layers for five windows) | 3.49 → 3.17 | 2.71 → 2.68 |
| CrocellKit 7 | 7.39 → 7.18 | 2.49 → 2.50 |

The overhead 1–2 kHz share in the first 10 ms moves from −9.6 to
−11.6 dB, still well above Virtuosity's −18.0 dB. The first 10 ms
also carry proportionally more treble after removing the duplicate.
The strongest 24 Hz interval in the 4–8 kHz band on hard overhead
hits at 30–100 ms still accounts for about 19% of the signal power.
Increasing angular scattering eightfold spread this line, but the
three-hit five-window error rose in all four groups.

On the same 16 MDB bell events, four-band mix errors for 0–100,
100–280 and 280–550 ms were 4.04/3.48/2.80 before and 4.03/3.48/2.81
dB after. First-window error improved 0.20 dB for FreeJazz and
worsened 0.23 dB for Shadows. There is no clear overall mix benefit
or new blind score for this revision.

I also tried shifting the initial cup load towards higher branches,
with a quadratic tilt at full contact (unity around 7.5 kHz). On
the eight hard hits the median strongest 24 Hz share as defined
above fell from −7.34 to −8.71 dB overhead and −8.59 to −10.98 dB
close. However the four 48 kHz errors all rose and the MDB errors
increased to 4.30/3.68/2.90 dB. This tilt is excluded.

All 144 solved comparison files remained finite, non-silent and
within full scale. Only the nine close bell, overhead bell and bell
roll files changed. A regression test covers overlapping tip loads,
saturation, decay and reset.

### Repeated bell strokes and spectral stability

Check whether the bell sounds artificial simply because it always
rings at the same frequencies. Compare three takes in each of
Virtuosity layers 1–3, and three groups of four Crocell hits in
order of increasing sample number. Play eight strikes at each of
0.4, 0.73 and 1.0 on the solved ride at radius 0.12, angle zero,
three seconds apart, keeping the engine running. Compare every
pair within each group. Take the median cosine similarity between
Hann spectral magnitudes in each group, then average over groups.
Identical shapes give 1. The simulation retains its natural tip
variation even at the same requested position.

| Perspective | 25–100 ms, 950–4000 Hz | 25–100 ms, 4–10 kHz | 300–650 ms, 950–4000 Hz | 300–650 ms, 4–10 kHz |
| --- | ---: | ---: | ---: | ---: |
| Crocell close | .95 | .82 | .91 | .92 |
| Simulated close | .91 | .91 | .93 | .94 |
| Virtuosity overheads | .94 | .82 | .93 | .81 |
| Simulated overheads | .87 | .86 | .90 | .91 |

There is no general lack of variation. The 4134 Hz branch does
dominate the late close sound above 4 kHz. At 300–650 ms it accounts
for about −2.2 dB of the 4–10 kHz band in a 12 Hz interval, versus
−3.5 for the strongest line in Crocell and −8.8 in Virtuosity.
The same comparison overhead is −5.2 dB. The earlier short waves
have a different problem. At 110–270 ms the strongest 12 Hz above
5.5 kHz and below 11 kHz is −10.3 dB relative to total close power,
compared with −17.9 and −17.3 in the two Paiste groups.

I tried rotating the short-wave quadratures by an angle proportional
to the magnitude of the ringing cup modes. On the three standard
hits the dominant short wave moved down by a median 33 Hz between
the first and last five frames of a 45 ms analysis stepped every
10 ms from 36 through 166 ms. All four recorded group medians were
within 6 Hz of zero. A second trial used the smoothed tip grain
to diffuse the phase with no fixed direction. This reduced the
strongest line on hard varied overhead hits from −7.34 to −9.9 dB
in the 30–100 ms test above. Five-window errors against Virtuosity
improved from 2.68 to 2.50 dB but both Paiste groups and Crocell
close worsened (1.73/1.60/2.50 to 1.76/1.65/2.62 dB). Neither
experiment is enabled. Independent random tuning on every stroke
would damage the observed stability of the lower partials.

### Gong bloom after blind listening

The listener identified the 24″ render by its sharp onset and stationary,
synth-like tone. The previous six-by-42 cyclic exchange could only pair
each upper mode with one low mode, and only on the first axis. The new
exchange samples both axes where present, using the existing deterministic
grain. A rotation preserves kinetic energy in the unit-mass bank. The
second stage of the mallet impulse models compression before release.
Strong low-mode motion gradually opens up a broader range of interactions,
including transfer via intermediate modes. This is a reduced model.
The grouped frequency ratios, directional weights, energy threshold and
roughly 0.67 s response time are empirical.

Run `python scripts/compare_percussion.py --gong REF_DIR OLD_DIR NEW_DIR`
with the three Gongs Unlimited demos in the manifest. The dry fixtures
use strength 0.72 and radius fraction 0.42. At 24 kHz, align to 9% of
the 45 Hz high-passed peak in the first 180 ms. Window boundaries are
0, 30, 160, 400, 900, 1650 and 2700 ms. Each window contributes its
mean square relative to the first 400 ms and five fractions of total
Hann spectral power with boundaries at 30, 150, 340, 700, 1600 and
4000 Hz. Error averages the 36 absolute dB differences. Rise measures
the change in the 700–1600 Hz share from 30–160 to 900–1650 ms.

| Opening strike | Error before → after (dB) | Recorded rise (dB) | Simulated rise before → after (dB) |
| --- | ---: | ---: | ---: |
| 24″ Atlantis Wind | 4.9 → 1.9 | +12.8 | −5.0 → +8.4 |
| 32″ Temple Wind | 6.0 → 2.8 | +17.5 | −5.7 → +4.9 |
| 40″ Chau | 6.3 → 2.8 | +3.0 | −5.8 → +5.3 |

These are development examples. The 24″ hit sounds rounder, with more
movement after contact. The 32″ swell remains too weak. Mean error in
the 30–150 Hz share rose from 0.8 to 1.2 dB. On 12 additional level
rises in the first 65 seconds of the same demos, using just the first
five windows, error at fixed strength 0.72 rose from 4.90 to 5.39 dB.
At full strength it stayed near 5.05 dB.

As a separate check after fitting, take the first five rises of at
least 7 dB across 100 ms, spaced at least four seconds apart, between
80 and 240 seconds in each demo. The 32″ yielded none. Compare the
same two fixed strengths without choosing one per excerpt.

| Later excerpts | Error at 0.72 (dB) | Error at 1.0 (dB) |
| --- | ---: | ---: |
| 24″ at 83.72, 92.12, 100.33, 114.46, 121.24 s | 6.63 → 7.94 | 6.37 → 4.93 |
| 40″ at 115.55, 152.91, 219.95, 226.91, 231.69 s | 9.93 → 12.72 | 9.63 → 8.37 |

These excerpts contain lingering notes and changes in playing technique.
The last three Chau excerpts have a sustained, sliding tone. There is
no known strike velocity or clean onset for each. These results show
sensitivity to the input and leave dynamic calibration open. They do
not establish an improvement across the whole performance.

The shared plate changes friction playing too. On the 20″ and 30″
constant-speed arcs, the strongest 1–3 s components with the 60 mm
ball remain at 102.5 and 64.5 Hz. With the 30 mm ball they move from
500 and 66 Hz to 289 and 184 Hz. The available recordings lack matching
hand motion and pressure, so these changes are unverified. All 61 dry
fixtures remained finite and audible. The 52 non-gong WAVs were byte
identical to the listening deck.

### Djembe hand contact and skin radiation

The listener correctly picked the ADJ7 recording and described a tom-like
synthetic note. The old center hit already rang at 64 Hz against 62 and
67 Hz on the two Meinl demos. Its 352 Hz component was much too prominent
and the energy above it disappeared quickly. Between 64 and 104 ms,
the 780–1400 Hz share was −78 dB vs −36 and −37 dB recorded.

The new strike applies a brief offset finger impulse and a wider palm
load about 3.5–4.5 ms later. The pressure acts on a single live bank of
32 circular membrane families, one cavity resonance and a wooden shell
mode. Excitation, microphone pickup, pressure reception and display use
the same spatial functions. Only the broad contact directly excites the
air column. Four distinct palm arrivals can be pending. Coincident
impulses add, and excess arrivals merge into the closest one. Damping
clears pending pressure. Light taps retain proportionally more hand
texture. The unresolved waves use a filtered noise tail with separate
contact and decay envelopes.

The [Russell and Haveman meeting abstract, 4aMUa4](https://backend.orbit.dtu.dk/ws/portalfiles/portal/4436434/Poulsen.pdf#page=13)
describes separate cavity and shell resonances. The open-bowl correction
here adds an effective air spring to the first circular skin mode. It
uses the disc mode's integrated area and the coupling control. This is
a loading approximation with a separate Helmholtz pole. The hand size,
timing, force curve, decay and radiation weights are fitted estimates.
Trials with additional velocity damping at the palm and imposed pitch
glide gave mixed results across strokes. Neither is enabled.

Run `python scripts/compare_percussion.py --djembe REF_DIR OLD_DIR NEW_DIR`.
At 24 kHz align at 9% of the first 85 ms peak after high passing at
45 Hz. Measure mean square relative to the first 100 ms and Hann power
fractions with boundaries of 0, 120, 208, 320, 490, 780, 1400, 2700,
4500 and 8500 Hz. Average the 40 absolute dB errors across four windows
bounded by 0, 9, 26, 64 and 104 ms. This limits contamination by the next
tap. The earlier 110–210 ms comparison still matters. The simulated edge
now falls 14.5 dB vs 10.4 previously and 6.3/8.1 in the phrases. The
second recorded hand contact makes that comparison ambiguous.

| Source | Center error before → after (dB) | Edge error before → after (dB) |
| --- | ---: | ---: |
| Meinl ADJ7 | 11.99 → 3.33 | 6.87 → 3.53 |
| Meinl HDJ1 | 14.08 → 3.81 | 10.30 → 6.42 |
| Additional ADJ7 excerpts (7 bass, 9 tone) | 17.07 → 7.96 | 9.18 → 5.21 |
| Additional HDJ1 excerpts (17 bass, 4 tone) | 17.94 → 8.18 | 9.35 → 5.48 |
| Independent recording, first two strokes | 15.81 → 6.01 | 11.86 → 8.70 |

The additional excerpts are development checks. Detect 8 dB rises over
10 ms above 700 Hz after the first two seconds, separated by at least
90 ms. Require preceding energy at least 7 dB below the first 100 ms.
Group by dominant bass or 208–320 Hz energy from 26–64 ms. These are
proxies for gestures. The player's hand position is unknown.

[Michi Henning's separate four-stroke demonstration](https://commons.wikimedia.org/wiki/File:Djembe_bass,_tone,_tonpalo,_slap.ogg)
was first checked after fitting. Align from 65 ms before peaks at
0.092, 1.586, 2.760 and 3.980 s. The table uses the same factory
instrument throughout. It is tuned lower than this recording. The
remaining two strokes have strong peaks around 568 and 1028 Hz.
Reusing the edge strike for them still gives 12.23 and 10.79 dB error.
The tone, tonpalo and slap need distinct excitation. In a short rhythm,
the revised bass has more body and the light taps are less pitched,
but the open hits still sound more uniform than the performances.

All 180 dry hits across nine positions, five angles, two ordinary builds
and two opposite parameter extremes were finite and audible. Only the
two djembe fixtures changed in the 61-file percussion comparison. These
checks do not replace a new blind listening test.
