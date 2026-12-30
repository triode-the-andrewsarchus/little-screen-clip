use super::*;
use crate::item::image_reader;

fn read(data: &[u8]) -> ImageResult<image::DynamicImage> {
    image_reader(data, None)?.decode()
}

fn sgi_header(rle: u8, bpc: u8, width: u8, height: u8, channels: u8) -> Vec<u8> {
    let mut bytes = vec![0; 512];
    bytes[..12].copy_from_slice(&[1, 0xda, rle, bpc, 0, 3, 0, width, 0, height, 0, channels]);
    bytes
}

#[test]
fn sgi_interleaves_raw_planes_bottom_to_top_and_keeps_alpha() {
    let mut bytes = sgi_header(0, 1, 2, 2, 4);
    bytes.extend([1, 2, 3, 4, 10, 20, 30, 40, 5, 6, 7, 8, 100, 110, 120, 130]);
    assert!(recognizes("rgb", &bytes[..16]));
    let image = read(&bytes).unwrap();
    assert_eq!(image.color(), ColorType::Rgba8);
    assert_eq!(
        image.as_bytes(),
        &[3, 30, 7, 120, 4, 40, 8, 130, 1, 10, 5, 100, 2, 20, 6, 110]
    );
    bytes.pop();
    assert!(read(&bytes).is_err());
}

#[test]
fn sgi_rle_preserves_sixteen_bit_samples_and_shared_rows() {
    let mut bytes = sgi_header(1, 2, 4, 2, 1);
    for value in [528u32, 528, 12, 12] {
        bytes.extend(value.to_be_bytes());
    }
    for value in [2u16, 0x1234, 0x82, 0x0001, 0xface, 0] {
        bytes.extend(value.to_be_bytes());
    }
    let image = read(&bytes).unwrap();
    assert_eq!(image.color(), ColorType::L16);
    assert_eq!(
        image.into_luma16().as_raw(),
        &[0x1234, 0x1234, 1, 0xface].repeat(2)
    );
    bytes[529] = 5;
    assert!(read(&bytes).is_err());
    bytes[529] = 2;
    bytes[512..516].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(read(&bytes).is_err());
}

#[test]
fn xpm_uses_color_preference_named_x11_colors_and_space_keys() {
    let bytes = br#"/* license */
        /* XPM */
        static const char *name[] = {
          /* dimensions */ "3 1 3 2 0 0",
          "   c None",
          "ab s foreground m white c dark slate gray3",
          "cd g #ffff00008000",
          "ab  cd"
        };"#;
    assert!(recognizes("xpm", bytes));
    let image = read(bytes).unwrap();
    assert_eq!(
        image.as_bytes(),
        &[121, 205, 205, 255, 0, 0, 0, 0, 255, 0, 128, 255]
    );
}

#[test]
fn escaped_c_strings_and_plain_xpm2_preserve_spaces() {
    let c = br#"/* XPM */
    static char *a[]={"2 1 2 1","\" c #abc","\\ c rgb:00/ff/00","\"\\"};"#;
    let plain = b"! XPM2\r\n2 1 2 1\r\na c #abc\r\n  c rgb:00/ff/00\r\na \r\n";
    let pixels = [170, 187, 204, 255, 0, 255, 0, 255];
    assert_eq!(read(c).unwrap().as_bytes(), &pixels);
    assert_eq!(read(plain).unwrap().as_bytes(), &pixels);
}

#[test]
fn xbm_reads_low_bits_first_and_pads_each_row() {
    let modern=b"// test\n#define x_width 9\n#define x_height 2\n#define x_hot_x 1\nstatic unsigned char x_bits[]={0x01,/*pad*/0xff,0x80,0xfe,};";
    let old = b"#define x_width 9\n#define x_height 2\nstatic short x_bits[]={0xff01,0xfe80};";
    for data in [modern.as_slice(), old] {
        assert!(recognizes("xbm", data));
        let image = read(data).unwrap();
        assert_eq!(
            image.as_bytes(),
            &[
                0, 255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 0, 255
            ]
        );
    }
}

#[test]
fn shared_extensions_require_matching_image_data() {
    assert!(!recognizes("rgb", &[0; 512]));
    assert!(!recognizes(
        "xpm",
        br#"<MPCVObject><Program type="Drum"/></MPCVObject>"#
    ));
    assert!(!recognizes("xbm", b"#define x_width 1024"));
    assert!(!recognizes("pgm", b"PROGRAM DATA"));
    for data in [
        b"P2\n# test\n2 1\n255\n0 255\n".as_slice(),
        b"P5\n2 1\n255\n\0\xff",
    ] {
        assert!(recognizes("pgm", data));
        assert_eq!(read(data).unwrap().as_bytes(), &[0, 255]);
    }
}

#[test]
fn hostile_palette_sizes_and_malformed_pixels_are_rejected() {
    for data in [
        b"! XPM2\n1 1 4294967295 1".as_slice(),
        b"! XPM2\n1 1 1 99999999",
        b"! XPM2\n1 1 1 1\na c black\nb\n",
        b"! XPM2\n2 1 1 1\na c #fff\na\n",
        b"#define x_width 1\n#define x_height 1\nstatic char x_bits[] = {0x1ff};",
        b"#define x_width 65535\n#define x_height 65535\nstatic char x_bits[] = {1};",
    ] {
        assert!(read(data).is_err());
    }
    let mut reader = image_reader(b"! XPM2\n2 1 1 1\na c #fff\naa\n", None).unwrap();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1);
    reader.limits(limits);
    assert!(reader.decode().is_err());
}
