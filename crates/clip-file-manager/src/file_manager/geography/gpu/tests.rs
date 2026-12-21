//! Opt-in native renderer checks, isolated from the desktop/compositor.
use super::*;
use std::ffi::{CString, c_char, c_void};

#[test]
fn current_raster_tiles_are_never_eviction_candidates() {
    let mut renderer = Renderer {
        frame: 4,
        ..Default::default()
    };
    let texture = glow::NativeTexture(std::num::NonZeroU32::new(1).unwrap());
    let active = (
        1,
        TileId {
            level: 0,
            x: 0,
            y: 0,
        },
    );
    let stale = (
        1,
        TileId {
            level: 0,
            x: 1,
            y: 0,
        },
    );
    renderer.tiles.insert(
        active,
        TextureTile {
            textures: [texture; 3],
            bytes: GPU_BUDGET,
            used: 4,
        },
    );
    renderer.tiles.insert(
        stale,
        TextureTile {
            textures: [texture; 3],
            bytes: 1,
            used: 3,
        },
    );
    assert_eq!(renderer.active_raster_budget(), 0);
    assert_eq!(renderer.eviction_candidate(), Some(stale));
    renderer.tiles.remove(&stale);
    assert_eq!(renderer.eviction_candidate(), None);
}

#[test]
fn a_long_line_does_not_expand_the_draw_for_short_road_segments() {
    let short = [0.0, 0.0, 0.001, 0.0, 1.0, 0.0];
    let long = [0.0, 0.0, 0.5, 0.0, 1.0, 0.0];
    let batch = Batch {
        tile: TileId {
            level: 0,
            x: 0,
            y: 0,
        },
        layer: Layer::RoadMajor,
        data: [short, long, short].concat(),
    };
    let (data, groups) = vector_ranges(&batch);
    assert_eq!(data.as_ref(), [short, short, long].concat());
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].count, 2);
    assert!(groups[0].span < 0.002);
    assert_eq!(
        (groups[1].start, groups[1].count, groups[1].span),
        (12, 1, 0.5)
    );
}

type Display = *mut c_void;
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetPlatformDisplay(
        platform: u32,
        native: *mut c_void,
        attributes: *const isize,
    ) -> Display;
    fn eglInitialize(display: Display, major: *mut i32, minor: *mut i32) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglChooseConfig(
        display: Display,
        attributes: *const i32,
        configs: *mut Display,
        size: i32,
        count: *mut i32,
    ) -> u32;
    fn eglCreatePbufferSurface(
        display: Display,
        config: Display,
        attributes: *const i32,
    ) -> Display;
    fn eglCreateContext(
        display: Display,
        config: Display,
        shared: Display,
        attributes: *const i32,
    ) -> Display;
    fn eglMakeCurrent(display: Display, draw: Display, read: Display, context: Display) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglDestroyContext(display: Display, context: Display) -> u32;
    fn eglDestroySurface(display: Display, surface: Display) -> u32;
    fn eglTerminate(display: Display) -> u32;
}
struct Headless {
    display: Display,
    surface: Display,
    context: Display,
}
impl Headless {
    fn new() -> Self {
        // SAFETY: EGL creates a private pbuffer and context on the calling test
        // thread. All attribute arrays are terminated and outputs initialized.
        unsafe {
            let display = eglGetPlatformDisplay(0x31dd, std::ptr::null_mut(), std::ptr::null());
            assert!(!display.is_null(), "No surfaceless EGL display");
            let (mut major, mut minor) = (0, 0);
            assert_ne!(eglInitialize(display, &mut major, &mut minor), 0);
            assert_ne!(eglBindAPI(0x30a2), 0);
            let attributes = [
                0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3038,
            ];
            let (mut config, mut count) = (std::ptr::null_mut(), 0);
            assert_ne!(
                eglChooseConfig(display, attributes.as_ptr(), &mut config, 1, &mut count),
                0
            );
            assert!(count > 0);
            let surface = eglCreatePbufferSurface(
                display,
                config,
                [0x3057, 512, 0x3056, 384, 0x3038].as_ptr(),
            );
            let context = eglCreateContext(
                display,
                config,
                std::ptr::null_mut(),
                [0x3098, 3, 0x30fb, 3, 0x30fd, 1, 0x3038].as_ptr(),
            );
            assert!(!surface.is_null() && !context.is_null());
            assert_ne!(eglMakeCurrent(display, surface, surface, context), 0);
            Self {
                display,
                surface,
                context,
            }
        }
    }
    fn viewport(&self) -> egui::PaintCallbackInfo {
        egui::PaintCallbackInfo {
            viewport: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512., 384.)),
            clip_rect: egui::Rect::EVERYTHING,
            pixels_per_point: 1.,
            screen_size_px: [512, 384],
        }
    }

    fn read_rgba(&self, gl: &glow::Context, pixels: &mut [u8]) {
        assert_eq!(pixels.len(), 512 * 384 * 4);
        // SAFETY: this test owns the current 512 × 384 pbuffer and the
        // destination has room for its complete tightly packed RGBA image.
        unsafe {
            gl.read_pixels(
                0,
                0,
                512,
                384,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(pixels)),
            );
        }
    }

    fn gl(&self) -> glow::Context {
        // SAFETY: this thread retains the matching context as current until Drop.
        unsafe {
            glow::Context::from_loader_function(|name| {
                eglGetProcAddress(CString::new(name).unwrap().as_ptr())
            })
        }
    }
}
impl Drop for Headless {
    fn drop(&mut self) {
        // SAFETY: all GPU owners are destroyed before this private test context.
        unsafe {
            eglMakeCurrent(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            eglDestroyContext(self.display, self.context);
            eglDestroySurface(self.display, self.surface);
            eglTerminate(self.display);
        }
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3"]
fn oversized_terrain_atlas_finishes_uploading_and_admits_vector_drawing() {
    let context = Headless::new();
    let gl = context.gl();
    let tiles = (0..97).map(|y| {
        Arc::new(SourceTile {
            id: TileId { level: 7, x: 0, y },
            color: Vec::new(),
            elevation: [50.0, 1.0].repeat(PADDED_EDGE * PADDED_EDGE),
            water: Vec::new(),
            elevation_range: Some([50.0; 2]),
        })
    });
    let mut surface = Surface::new(tiles, 10.0);
    surface.patches = (0..700)
        .map(|i| {
            let id = TileId {
                level: 7,
                x: i % 16,
                y: i / 16,
            };
            (
                id,
                terrain::Patch {
                    source: TileId { x: 0, ..id },
                    region: id,
                },
            )
        })
        .collect();

    // SAFETY: Headless makes this private context current on this thread.
    // All resources and uploads belong to that context. No unpack buffer or
    // non-default pixel skips/strides are configured.
    unsafe {
        let resources = Resources::new(&gl).unwrap();
        let program = resources.terrain_vector_program;
        let mut renderer = Renderer {
            resources: Some(resources),
            ..Default::default()
        };
        gl.use_program(Some(program));
        let settled = (0..13).any(|_| !renderer.heights.bind(&gl, program, 1, &surface).unwrap());
        assert!(
            settled,
            "The atlas must stop reporting uploads after its admitted pages are ready"
        );
        assert!(!renderer.heights.bind(&gl, program, 1, &surface).unwrap());
        gl.use_program(None);
        renderer.destroy(&gl);
        assert_eq!(gl.get_error(), glow::NO_ERROR);
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3"]
fn map_callback_cleans_gl_state_on_success_and_error() {
    let context = Headless::new();
    let gl = context.gl();
    // SAFETY: Headless owns and makes this private context current on this
    // thread. Resources, draws and cleanup use it until teardown below.
    unsafe {
        let resources = Resources::new(&gl).unwrap();
        for outcome in [Ok(()), Err("draw error")] {
            let finished = with_map_gl_cleanup(&gl, || {
                gl.enable(glow::DEPTH_TEST);
                gl.depth_mask(false);
                gl.active_texture(glow::TEXTURE7);
                gl.bind_vertex_array(Some(resources.vao));
                gl.use_program(Some(resources.program));
                outcome
            });
            assert_eq!(finished, outcome);
            assert!(!gl.is_enabled(glow::DEPTH_TEST));
            assert!(gl.get_parameter_bool(glow::DEPTH_WRITEMASK));
            assert_eq!(
                gl.get_parameter_i32(glow::ACTIVE_TEXTURE),
                glow::TEXTURE0 as i32
            );
            assert_eq!(gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING), 0);
            assert_eq!(gl.get_parameter_i32(glow::CURRENT_PROGRAM), 0);
        }
        Renderer {
            resources: Some(resources),
            ..Default::default()
        }
        .destroy(&gl);
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3"]
fn sky_texture_upload_checks_gl_errors_and_restores_bindings() {
    let context = Headless::new();
    let gl = context.gl();
    let source = super::super::sky::Texture {
        size: [1, 1],
        pixels: Arc::from([255, 0, 0]),
    };
    // SAFETY: this private context is current, unpacking uses client memory
    // with default row and skip parameters, and the RGB slice fits the image.
    unsafe {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 8);
        for inject_error in [false, true] {
            if inject_error {
                gl.enable(u32::MAX);
            }
            let result = sky::upload(&gl, &source);
            assert_eq!(gl.get_parameter_i32(glow::UNPACK_ALIGNMENT), 8);
            assert_eq!(
                gl.get_parameter_i32(glow::ACTIVE_TEXTURE),
                glow::TEXTURE0 as i32
            );
            gl.active_texture(glow::TEXTURE3);
            assert_eq!(gl.get_parameter_i32(glow::TEXTURE_BINDING_2D), 0);
            gl.active_texture(glow::TEXTURE0);
            assert_eq!(gl.get_error(), glow::NO_ERROR);
            if inject_error {
                assert!(result.unwrap_err().contains("Sky texture upload failed"));
            } else {
                gl.delete_texture(result.unwrap());
            }
        }
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3"]
fn vector_upload_checks_gl_errors_and_restores_bindings() {
    let context = Headless::new();
    let gl = context.gl();
    let source = Batch {
        tile: TileId {
            level: 0,
            x: 0,
            y: 0,
        },
        layer: Layer::RoadMajor,
        data: vec![0.0, 0.0, 0.001, 0.0, 1.0, 0.0],
    };
    // SAFETY: Headless keeps this private context current for the uploads,
    // binding queries and object deletion.
    unsafe {
        for inject_error in [false, true] {
            if inject_error {
                gl.enable(u32::MAX);
            }
            let result = VectorBatch::upload(&gl, &source, 1);
            assert_eq!(gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING), 0);
            assert_eq!(gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING), 0);
            assert_eq!(gl.get_error(), glow::NO_ERROR);
            if inject_error {
                assert!(matches!(result, Err(error) if error.contains("Map vector upload failed")));
            } else {
                result.unwrap().destroy(&gl);
            }
        }
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3; run explicitly on hardware or Mesa llvmpipe"]
fn native_renderer_reuses_tiles_on_camera_changes_and_retires_resources() {
    let context = Headless::new();
    let gl = context.gl();
    let count = PADDED_EDGE * PADDED_EDGE;
    let tile = Arc::new(SourceTile {
        id: TileId {
            level: 0,
            x: 1,
            y: 0,
        },
        color: [80, 160, 60, 255].repeat(count),
        elevation: [1000.0, 1.0].repeat(count),
        water: vec![0; count * 2],
        elevation_range: Some([1000.0, 1000.0]),
    });
    let mut renderer = Renderer::default();
    let mut frame = Frame {
        source: 1,
        size: [512., 384.],
        camera: GlobeCamera {
            center_lat: 0.,
            center_lon: 45.,
            ..GlobeCamera::default()
        },
        style: BasemapStyle::Natural,
        contours: None,
        tiles: vec![tile],
        terrain: None,
        scene: None,
        rivers: Vec::new(),
        details: Vec::new(),
        sky: None,
        star_trail: 0.0,
        animation_seconds: 0.0,
        show_sky: false,
        moon_view: false,
        lunar: None,
        lunar_albedo: None,
        planet_maps: Default::default(),
        readable_sky: false,
        show_constellations: false,
        earth_sun: None,
        auroras: true,
        directional_light: 1.0,
        layers: Layers {
            countries: true,
            states: true,
            rivers: true,
            roads: true,
        },
    };
    let info = context.viewport();
    // SAFETY: context remains current on this thread through all draws/teardown.
    unsafe {
        assert!(!renderer.paint(&gl, &info, &frame).unwrap());
        assert_eq!(renderer.tiles.len(), 1);
        let textures = renderer.tiles.values().next().unwrap().textures;
        let bytes = renderer.bytes;
        let mut pixels = vec![0u8; 512 * 384 * 4];
        context.read_rgba(&gl, &mut pixels);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[1] as u16 > p[0] as u16 + 20 && p[1] as u16 > p[2] as u16 + 20),
            "Native callback did not draw the source tile"
        );
        for zoom in [1.0, 3.15, 6.0, 512.0] {
            frame.camera.zoom = zoom;
            frame.camera.center_lon += 0.0049;
            assert!(!renderer.paint(&gl, &info, &frame).unwrap());
            assert_eq!(renderer.tiles.values().next().unwrap().textures, textures);
            assert_eq!(renderer.bytes, bytes);
        }
        frame.camera.zoom = 6.0;
        let key = *RiverKey::visible(&frame.camera, frame.size, true, 0)
            .first()
            .unwrap();
        frame.rivers.push((
            key,
            Arc::new(Scene {
                batches: vec![Batch {
                    tile: key.tile,
                    layer: Layer::RiverLarge,
                    data: vec![44., -1., 46., 1., 100., 0.],
                }],
                index: Default::default(),
            }),
        ));
        assert!(!renderer.paint(&gl, &info, &frame).unwrap());
        assert_eq!(renderer.vectors.len(), 1);
        let buffer = renderer.vectors.values().next().unwrap().buffer;
        frame.camera.center_lon += 0.0049;
        renderer.paint(&gl, &info, &frame).unwrap();
        assert_eq!(renderer.vectors.values().next().unwrap().buffer, buffer);
        frame.camera.zoom = 10.0;
        frame.rivers[0].0 = *RiverKey::visible(&frame.camera, frame.size, true, 0)
            .first()
            .unwrap();
        renderer.paint(&gl, &info, &frame).unwrap();
        assert_eq!(
            renderer.vectors.len(),
            2,
            "River detail bands need distinct GPU identities"
        );
        let mut detail_pixel = [0u8; 4];
        gl.read_pixels(
            450,
            300,
            1,
            1,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut detail_pixel)),
        );
        // At zoom 10 the vegetation tint is fully applied while flat terrain
        // still matches the overview luminance (see geography_gpu_acceptance.py).
        // The Natural style applies 0.84 exposure to this [80, 160, 60] tile.
        let overview = [67, 134, 50, 255];
        let luma = |[r, g, b, _]: [u8; 4]| {
            0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
        };
        assert!(
            (luma(detail_pixel) - luma(overview)).abs() <= 1.0
                && detail_pixel[0] > overview[0] + 10
                && detail_pixel[1] > detail_pixel[0].saturating_add(20)
                && detail_pixel[1] > detail_pixel[2].saturating_add(20)
                && detail_pixel[3] == 255,
            "Natural detail must tint vegetation without darkening flat land: {detail_pixel:?}"
        );
        // Observed water remains true black in Oilslick, even above sea level.
        Arc::get_mut(&mut frame.tiles[0]).unwrap().water.fill(255);
        frame.style = BasemapStyle::Oilslick;
        frame.source = 2;
        renderer.paint(&gl, &info, &frame).unwrap();
        gl.read_pixels(
            450,
            300,
            1,
            1,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut detail_pixel)),
        );
        assert_eq!(detail_pixel, [0, 0, 0, 255]);
        assert_eq!(
            renderer.tiles.len(),
            2,
            "Asset generations must use separate texture identities"
        );
        assert_ne!(
            renderer
                .tiles
                .get(&(2, frame.tiles[0].id))
                .unwrap()
                .textures,
            textures
        );
        // A wide, low-zoom flat view must paint repeated worlds at both edges.
        frame.source = 3;
        frame.style = BasemapStyle::Natural;
        frame.rivers.clear();
        frame.camera.mode = little_clip_core::geography::basemap::ProjectionMode::Map2D;
        frame.camera.zoom = 0.75;
        frame.camera.center_lat = 0.0;
        frame.camera.constrain_view(512.0, 128.0);
        frame.tiles = (0..2)
            .map(|x| {
                Arc::new(SourceTile {
                    id: TileId { level: 0, x, y: 0 },
                    color: [80, 160, 60, 255].repeat(count),
                    elevation: Vec::new(),
                    water: vec![0; count * 2],
                    elevation_range: None,
                })
            })
            .collect();
        let wide = egui::PaintCallbackInfo {
            viewport: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512.0, 128.0)),
            ..info
        };
        gl.clear_color(1.0, 0.0, 1.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        while renderer.paint(&gl, &wide, &frame).unwrap() {}
        for x in [0, 128, 256, 384, 511] {
            gl.read_pixels(
                x,
                320,
                1,
                1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut detail_pixel)),
            );
            assert!(
                detail_pixel
                    .iter()
                    .zip(overview)
                    .all(|(&actual, expected)| actual.abs_diff(expected) <= 1),
                "Flat map did not cover x={x} with the exposed land color: {detail_pixel:?}"
            );
        }
        // The Earth lighting switch remains effective on a close flat
        // map with no optional sky scene, then restores the original colors.
        frame.camera.zoom = 1024.;
        frame.earth_sun = Some([-150_000_000., 0., 0.]);
        renderer.paint(&gl, &info, &frame).unwrap();
        context.read_rgba(&gl, &mut pixels);
        let green = (192 * 512 + 256) * 4 + 1;
        let dark = pixels[green];
        frame.earth_sun = None;
        renderer.paint(&gl, &info, &frame).unwrap();
        context.read_rgba(&gl, &mut pixels);
        assert!(
            dark < pixels[green] / 2,
            "Earth night {dark}, unlit {}",
            pixels[green]
        );
        renderer.destroy(&gl);
        assert!(
            renderer.tiles.is_empty()
                && renderer.vectors.is_empty()
                && renderer.resources.is_none()
        );
        assert_eq!(gl.get_error(), glow::NO_ERROR);
    }
}

#[test]
#[ignore = "requires surfaceless EGL OpenGL 3.3"]
fn detailed_roads_replace_fallback_only_inside_the_available_cell() {
    use crate::file_manager::geography::detail::{self, Class, Stroke};
    use little_clip_core::geography::basemap::ProjectionMode;
    use std::collections::BTreeMap;

    let context = Headless::new();
    let gl = context.gl();
    let mut renderer = Renderer::default();
    let base_cell = TileId::at(4, 0.02, 0.06);
    let detail_cell = TileId::at(detail::LEVEL, 0.02, 0.06);
    let camera = GlobeCamera {
        center_lat: 0.04,
        center_lon: 0.0,
        zoom: 420.0,
        mode: ProjectionMode::Map2D,
        orbit: Default::default(),
    };
    assert!(
        detail::visible(
            &GlobeCamera {
                zoom: 12.0,
                ..camera
            },
            [512.0, 384.0],
            true
        )
        .is_empty()
    );
    assert!(detail::visible(&camera, [512.0, 384.0], true).contains(&detail_cell));
    let mut frame = Frame {
        source: 1,
        size: [512.0, 384.0],
        camera,
        style: BasemapStyle::Natural,
        contours: None,
        tiles: Vec::new(),
        terrain: None,
        scene: Some(Arc::new(Scene {
            batches: vec![Batch {
                tile: base_cell,
                layer: Layer::RoadMajor,
                data: vec![-0.12, 0.02, 0.12, 0.02, 0.0, 0.0],
            }],
            index: BTreeMap::from([(base_cell, vec![0])]),
        })),
        rivers: Vec::new(),
        layers: Layers {
            countries: true,
            states: true,
            rivers: true,
            roads: true,
        },
        details: Vec::new(),
        sky: None,
        star_trail: 0.0,
        animation_seconds: 0.0,
        show_sky: false,
        moon_view: false,
        lunar: None,
        lunar_albedo: None,
        planet_maps: Default::default(),
        readable_sky: false,
        show_constellations: false,
        earth_sun: None,
        auroras: true,
        directional_light: 1.0,
    };
    let detail_tile = Arc::new(detail::Tile {
        batches: vec![Batch {
            tile: detail_cell,
            layer: Layer::Detailed(Stroke {
                stack: 0,
                fill: true,
                class: Class::Residential,
                flags: 0,
            }),
            data: vec![0.01, 0.06, 0.12, 0.06, 0.0, 0.0],
        }],
        labels: Vec::new(),
    });
    let info = context.viewport();
    let rendered = |pixels: &[u8], lat, lon| {
        let [x, y] = camera.project(lat, lon, 512.0, 384.0).unwrap();
        let x = x as usize;
        let y = 383 - y as usize;
        (y - 1..=y + 1).any(|row| pixels[(row * 512 + x) * 4] > 45)
    };
    let mut draw = |frame: &Frame| {
        let mut pixels = vec![0u8; 512 * 384 * 4];
        // SAFETY: the test pbuffer belongs to this thread for the draw and read.
        unsafe {
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            renderer.paint(&gl, &info, frame).unwrap();
            context.read_rgba(&gl, &mut pixels);
        }
        pixels
    };
    let before = draw(&frame);
    assert!(rendered(&before, 0.02, -0.06) && rendered(&before, 0.02, 0.06));
    frame.details.push((detail_cell, detail_tile));
    let after = draw(&frame);
    assert!(
        rendered(&after, 0.02, -0.06),
        "uncovered Natural Earth line remains"
    );
    assert!(
        !rendered(&after, 0.02, 0.06),
        "covered Natural Earth line is suppressed"
    );
    assert!(rendered(&after, 0.06, 0.06), "detailed street is drawn");
    // SAFETY: the same context is still current.
    unsafe { renderer.destroy(&gl) };
}

#[test]
#[ignore = "requires surfaceless EGL and installed world maps under LITTLE_CLIP_STAR_FIXTURE"]
fn installed_planets_render_in_both_projections() {
    use crate::file_manager::geography::{map_camera, solar};
    use little_clip_core::geography::basemap::ProjectionMode;
    let root = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
    let cache = solar::assets::MapCache::new(root.clone());
    let context = Headless::new();
    let gl = context.gl();
    let mut renderer = world::Renderer::default();
    let info = context.viewport();
    let planets = crate::file_manager::geography::sky::PLANET_IDS;
    for id in planets.into_iter().chain([511, 632, 902, -3]) {
        let target = solar::body(id).unwrap();
        let texture = cache.load_map(&root, id, false).unwrap();
        assert_eq!(texture.is_some(), planets.contains(&id));
        for mode in [ProjectionMode::Globe3D, ProjectionMode::Map2D] {
            let camera = GlobeCamera {
                mode,
                center_lat: 15.,
                zoom: 1.,
                ..map_camera::lunar_camera()
            };
            let mut frame = solar::world::Frame::new(target, camera, [512., 384.], texture.clone());
            frame.focus(target, 9150.5, true);
            let mut pixels = vec![0; 512 * 384 * 4];
            // SAFETY: all draws and the RGBA readback use the private current pbuffer.
            unsafe {
                gl.clear_color(0.08, 0.08, 0.08, 1.);
                gl.clear(glow::COLOR_BUFFER_BIT);
                renderer
                    .draw(&gl, &info, &frame, world::FULL_REGION)
                    .unwrap();
                context.read_rgba(&gl, &mut pixels);
                assert_eq!(gl.get_error(), glow::NO_ERROR);
            }
            let center = &pixels[132 * 512 * 4..252 * 512 * 4];
            let range = center.chunks_exact(4).map(|rgb| rgb[0]);
            assert!(
                range.clone().max().unwrap() - range.min().unwrap() > 5,
                "{} {mode:?}",
                target.name
            );
        }
    }
    // SAFETY: the renderer's owning context remains current.
    unsafe { renderer.destroy(&gl) };
}

pub(in crate::file_manager::geography) fn check_stellar_frames(
    frames: impl Iterator<Item = super::super::solar::world::Backdrop>,
) {
    let context = Headless::new();
    let gl = context.gl();
    let info = context.viewport();
    let mut renderer = stellar::Renderer::default();
    let mut pixels = vec![0; 512 * 384 * 4];
    // SAFETY: this test owns the current pbuffer and all renderer resources.
    unsafe {
        for frame in frames {
            let scene = frame.stellar.as_ref().unwrap();
            gl.clear_color(0.08, 0.08, 0.08, 1.);
            gl.clear(glow::COLOR_BUFFER_BIT);
            renderer.draw(&gl, &info, &frame, scene).unwrap();
            context.read_rgba(&gl, &mut pixels);
            assert_eq!(gl.get_error(), glow::NO_ERROR);
            let changed = pixels
                .chunks_exact(4)
                .filter(|p| p[0].abs_diff(20) > 6 || p[2].abs_diff(20) > 6)
                .count();
            assert!(changed > 200, "{}", scene.focus.system.name);
        }
        renderer.destroy(&gl);
    }
}
