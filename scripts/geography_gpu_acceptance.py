#!/usr/bin/env python3
"""Compile and draw the production map shaders on a private surfaceless EGL context.

Requires PyOpenGL, NumPy, Pillow and an EGL OpenGL implementation. No compositor,
application, clipboard, display settings or downloaded map assets are touched.
"""
import argparse
import ctypes
import json
import os
import re
from pathlib import Path
import statistics
import time

os.environ.setdefault("PYOPENGL_PLATFORM", "egl")
from OpenGL import EGL, GL
from OpenGL.EGL.EXT.platform_base import eglGetPlatformDisplayEXT
from OpenGL.GL.shaders import compileProgram, compileShader
import numpy as np
from PIL import Image


def context(width, height):
    display = eglGetPlatformDisplayEXT(0x31DD, None, None)  # EGL_PLATFORM_SURFACELESS_MESA
    major, minor = EGL.EGLint(), EGL.EGLint()
    assert EGL.eglInitialize(display, major, minor)
    assert EGL.eglBindAPI(EGL.EGL_OPENGL_API)
    attrs = (EGL.EGLint * 15)(EGL.EGL_SURFACE_TYPE, EGL.EGL_PBUFFER_BIT,
        EGL.EGL_RENDERABLE_TYPE, EGL.EGL_OPENGL_BIT, EGL.EGL_RED_SIZE, 8,
        EGL.EGL_GREEN_SIZE, 8, EGL.EGL_BLUE_SIZE, 8, EGL.EGL_ALPHA_SIZE, 8,
        EGL.EGL_DEPTH_SIZE, 24, EGL.EGL_NONE)
    configs, count = (EGL.EGLConfig * 1)(), EGL.EGLint()
    assert EGL.eglChooseConfig(display, attrs, configs, 1, count) and count.value
    surface_attrs = (EGL.EGLint * 5)(EGL.EGL_WIDTH, width, EGL.EGL_HEIGHT, height, EGL.EGL_NONE)
    surface = EGL.eglCreatePbufferSurface(display, configs[0], surface_attrs)
    context_attrs = (EGL.EGLint * 7)(0x3098, 3, 0x30FB, 3, 0x30FD, 1, EGL.EGL_NONE)
    ctx = EGL.eglCreateContext(display, configs[0], EGL.EGL_NO_CONTEXT, context_attrs)
    assert surface and ctx and EGL.eglMakeCurrent(display, surface, surface, ctx)
    return display, surface, ctx


def program(root, name):
    def perspective(source):
        version, body = source.split("\n", 1)
        return f"{version}\n{(root / 'perspective.glsl').read_text()}\n{body}"

    vertex_name = "sky" if name in ("world", "stellar", "turtles", "epilogue") else name
    vertex = (root / f"{vertex_name}.vert").read_text()
    if name == "map":
        vertex = perspective(vertex)
    fragment_name = "vector" if name == "terrain_vector" else name
    fragment = (root / f"{fragment_name}.frag").read_text()
    shared = root.parents[1] if name in ("stars", "cosmos") else root

    def include(match):
        source = match[1]
        folder = shared / "gpu/sky/cosmos" if source in ("disk", "spiral") else shared
        return (folder / f"{source}.glsl").read_text()

    vertex, fragment = [re.sub(r"#include <(\w+)>", include, text) for text in (vertex, fragment)]
    if name in ("map", "sky"):
        version, body = fragment.split("\n", 1)
        fragment = f"{version}\n{(root / 'eclipse.glsl').read_text()}\n{(root / 'atmosphere.glsl').read_text()}\n{body}"
    shaders = [
        compileShader(vertex, GL.GL_VERTEX_SHADER),
        compileShader(fragment, GL.GL_FRAGMENT_SHADER),
    ]
    if name == "terrain_vector":
        shaders.append(compileShader(
            perspective((root / "terrain_vector.geom").read_text()), GL.GL_GEOMETRY_SHADER
        ))
    return compileProgram(*shaders, validate=False)


def texture(internal, external, data_type, data):
    tex = GL.glGenTextures(1)
    GL.glBindTexture(GL.GL_TEXTURE_2D, tex)
    for field in [GL.GL_TEXTURE_MIN_FILTER, GL.GL_TEXTURE_MAG_FILTER]:
        GL.glTexParameteri(GL.GL_TEXTURE_2D, field, GL.GL_LINEAR)
    for field in [GL.GL_TEXTURE_WRAP_S, GL.GL_TEXTURE_WRAP_T]:
        GL.glTexParameteri(GL.GL_TEXTURE_2D, field, GL.GL_CLAMP_TO_EDGE)
    GL.glTexImage2D(GL.GL_TEXTURE_2D, 0, internal, data.shape[1], data.shape[0], 0, external, data_type, data)
    return tex


def check_eclipse_horizon(raster, draw, center, row, color_texture):
    # Use a uniform ocean to isolate the lighting at the first test GPX point.
    # WGS84 vectors are from DE440 at 2024-04-08 16:40 UTC; NASA puts the
    # centerline at 7.515° S, 156.4° W, with the Sun 2° above the horizon.
    uniform = lambda name: GL.glGetUniformLocation(raster, name)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    ocean = texture(GL.GL_RGBA8, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE,
        np.full((2, 2, 4), [37, 104, 171, 255], np.uint8))
    GL.glUniform1f(uniform("u_earth_lighting"), 1.0)
    GL.glUniform1i(uniform("u_black_marble"), 0)
    GL.glUniform3f(uniform("u_sun"), 51799050, -139190000, 19727226)
    GL.glUniform3f(uniform("u_moon"), 118469.32, -336412.8, 46492.25)
    eclipse_rows = []
    for enabled in [0, 1]:
        GL.glUniform1i(uniform("u_solar_possible"), enabled)
        draw(lat=-7.515, lon=-158.4, blend=0, zoom=4)
        pixels = GL.glReadPixels(center - 35, row, 71, 1, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        eclipse_rows.append(np.frombuffer(pixels, dtype=np.uint8).reshape(71, 4)[:, 2].astype(int))
    day, eclipsed = eclipse_rows
    dimming = day - eclipsed
    assert dimming[0] == 0 and dimming[-1] > 30
    assert np.abs(np.diff(dimming, axis=0)).max() < 12, "Hard eclipse shadow edge at the horizon"
    assert eclipsed[:-1].max() <= eclipsed[-1] + 2, "Bright band on the twilight side of totality"
    GL.glBindTexture(GL.GL_TEXTURE_2D, color_texture)
    GL.glDeleteTextures([ocean])
    GL.glUniform1i(uniform("u_solar_possible"), 0)
    GL.glUniform1f(uniform("u_earth_lighting"), 0.0)


def check_sky_sizes(root, width, height):
    sky = program(root, "sky")
    GL.glUseProgram(sky)
    uniform = lambda name: GL.glGetUniformLocation(sky, name)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    background = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, np.zeros((4, 4, 3), np.uint8))
    identity = np.eye(3, dtype=np.float32)
    for matrix in ["u_camera_basis", "u_inertial_from_fixed"]:
        GL.glUniformMatrix3fv(uniform(matrix), 1, False, identity)
    focal = .95 * height
    eye = 6378.137 * (1 + (focal / (.43 * height)) ** 2) ** .5
    GL.glUniform2f(uniform("u_fov"), width / (2 * focal), height / (2 * focal))
    GL.glUniform1f(uniform("u_camera_distance"), eye)
    GL.glUniform1f(uniform("u_opacity"), 1.0)
    GL.glUniform3f(uniform("u_sun"), .55 * 150e6, .18 * 150e6, eye - 150e6)
    GL.glUniform3f(uniform("u_lunar_sun"), 0.0, 0.0, 150e6)
    GL.glUniform3f(uniform("u_lunar_earth"), 0.0, 1e7, 0.0)

    def render_sky(readable, moon_x, marker=False, body_zoom=1.0):
        GL.glUniform1i(uniform("u_readable_sky"), readable)
        GL.glUniform1f(uniform("u_readable_disk_zoom"), body_zoom)
        GL.glUniform3f(uniform("u_moon"), moon_x * 384400.0, .18 * 384400.0, eye - 384400.0)
        venus = (.45 * 150e6, -.35 * 150e6, eye - 150e6) if marker else (0, 0, 0)
        GL.glUniform3f(uniform("u_planets[1]"), *venus)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(pixels, dtype=np.uint8).reshape(height, width, 4)

    actual = render_sky(0, -.55)
    GL.glUniform1f(uniform("u_atmosphere"), 1.)
    scattered = render_sky(0, -.55)
    y, x = np.indices(scattered.shape[:2])
    radial = np.hypot(x+.5-width/2, y+.5-height/2)/(.43*height)
    delta = scattered[:, :, :3].astype(int) - actual[:, :, :3]
    assert not delta[radial > 1.03].any(), "Earth air extends outside its shell"
    assert delta[(radial > 1.) & (x > width*.75), 2].max() > 15
    GL.glUniform1f(uniform("u_atmosphere"), 0.)
    readable = render_sky(1, -.55)
    for x, threshold in [(slice(0, width // 2), 100), (slice(width // 2, width), 235)]:
        assert np.count_nonzero(readable[:, x, 0] > threshold) > 100 * np.count_nonzero(actual[:, x, 0] > threshold)
    distant = render_sky(1, -.55, body_zoom=.14)
    for x, threshold in [(slice(0, width // 2), 100), (slice(width // 2, width), 235)]:
        count = lambda pixels: np.count_nonzero(pixels[:, x, 0] > threshold)
        assert count(actual) < count(distant) < count(readable) / 5
    assert np.array_equal(actual, render_sky(0, -.55, body_zoom=.14))
    actual_marker = render_sky(0, -.55, marker=True)[:height // 2, :, 0]
    readable_marker = render_sky(1, -.55, marker=True)[:height // 2, :, 0]
    actual_pixels = np.count_nonzero(actual_marker > 100)
    readable_pixels = np.count_nonzero(readable_marker > 100)
    assert readable_pixels >= 100 * actual_pixels > 0, (actual_pixels, readable_pixels)
    for moon_x in [.55, .525]:
        assert np.array_equal(render_sky(0, moon_x), render_sky(1, moon_x)), "Solar conjunction changed optical disks"

    # A resolved nearby planet should sample its installed map while the
    # download-free point marker behavior remains available for other bodies.
    GL.glUniform3f(uniform("u_planets[2]"), -65000, -28000, eye - 97000)
    flat = render_sky(0, -.55)
    GL.glActiveTexture(GL.GL_TEXTURE6)
    surface = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                      np.full((8, 8, 3), [35, 175, 235], dtype=np.uint8))
    GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
    GL.glUniform1i(uniform("u_planet_maps[2]"), 6)
    GL.glUniform1i(uniform("u_planet_maps_mask"), 1 << 2)
    mapped = render_sky(0, -.55)
    center_x = round(width / 2 - 65000 * focal / 97000)
    center_y = round(height / 2 - 28000 * focal / 97000)
    assert int(mapped[center_y, center_x, 2]) - int(mapped[center_y, center_x, 0]) > 30
    assert mapped[center_y, center_x, 0] < flat[center_y, center_x, 0] / 2
    GL.glUniform3f(uniform("u_planets[2]"), 0, 0, 0)
    GL.glUniform1i(uniform("u_planet_maps_mask"), 0)
    GL.glDeleteTextures([surface])
    GL.glActiveTexture(GL.GL_TEXTURE0)

    GL.glDeleteTextures([background])
    GL.glDeleteProgram(sky)


def check_star_trails(root, width, height):
    GL.glActiveTexture(GL.GL_TEXTURE0)
    # A sparse map isolates point sources so gaps in the exposure are visible.
    stars = np.full((512, 4096, 3), 5, dtype=np.uint8)
    stars[255:257, 2046:2050] = [255, 181, 95]
    star_texture = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, stars)
    GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_WRAP_S, GL.GL_REPEAT)
    equator = np.asarray([[0, -1, 0], [0, 0, 1], [-1, 0, 0]], dtype=np.float32)
    # World rays are in the ecliptic frame before converting to equatorial.
    to_ecliptic = np.asarray([[1, 0, 0], [0, .917482, .397777],
                              [0, -.397777, .917482]], dtype=np.float32)
    for name in ("sky", "world"):
        shader = program(root, name)
        GL.glUseProgram(shader)
        loc = lambda uniform: GL.glGetUniformLocation(shader, uniform)
        GL.glUniform1i(loc("u_stars"), 0)
        GL.glUniform2f(loc("u_fov"), width / (1.9 * height), 1 / 1.9)
        if name == "sky":
            GL.glUniformMatrix3fv(loc("u_camera_basis"), 1, False, equator)
            GL.glUniformMatrix3fv(loc("u_inertial_from_fixed"), 1, False, np.eye(3, dtype=np.float32))
            GL.glUniform3f(loc("u_sun"), -150e6, 0, 0)
            GL.glUniform3f(loc("u_moon"), -384400, 0, 0)
            GL.glUniform1f(loc("u_opacity"), 1)
        else:
            GL.glUniformMatrix3fv(loc("u_axes"), 1, False, equator @ to_ecliptic.T)
            GL.glUniform1i(loc("u_background_only"), 1)
            GL.glUniform1i(loc("u_has_stars"), 1)
            GL.glUniform1f(loc("u_sky_brightness"), 1)

        def expose(turns):
            GL.glUniform1f(loc("u_star_trail"), turns)
            GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
            pixels = GL.glReadPixels(0, height // 2, width, 1, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
            return np.frombuffer(pixels, dtype=np.uint8).reshape(width, 4)

        sharp = expose(0.0)
        stars_at = lambda row: np.flatnonzero(row[:, 0] > 19)
        sharp_points = stars_at(sharp)
        short = stars_at(expose(0.003))
        forward = stars_at(expose(0.012))
        reverse = stars_at(expose(-0.012))
        assert 0 < len(sharp_points) < len(short) < len(forward) - 8, (name, sharp_points, short, forward)
        assert forward.min() < sharp_points.min() - 10 and reverse.max() > sharp_points.max() + 10
        assert np.all(np.diff(forward) == 1) and np.all(np.diff(reverse) == 1), name
        assert np.array_equal(sharp, expose(0.0)), "The exposure failed to return to a sharp sky"
        GL.glDeleteProgram(shader)
    GL.glDeleteTextures([star_texture])


def check_stellar_systems(root, width, height, output):
    shader = program(root, "stellar")
    GL.glUseProgram(shader)
    loc = lambda s: GL.glGetUniformLocation(shader, s)
    GL.glDisable(GL.GL_BLEND)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    sky = np.zeros((height, width, 3), np.uint8)
    sky[:, ::12, :] = 210
    background = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, sky)
    GL.glUniformMatrix3fv(loc("axes"), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniform2f(loc("fov"), .6*width/height, .6)
    GL.glUniform1f(loc("pixel"), 1.2/height)
    GL.glUniform2f(loc("clock_time"), 9018., 5.)
    GL.glUniform1i(loc("count"), 1)
    GL.glUniform1i(loc("lens"), 1)
    GL.glUniform3f(loc("pole"), .48, .64, .6)

    def draw(kind, angle, size=1., temp=5000., phase=.4, profile=0.):
        GL.glUniform4f(loc("disks[0]"), 0, 0, -1, angle)
        GL.glUniform4f(loc("model[0]"), kind, size, temp, phase)
        GL.glUniform4f(loc("companion[0]"), 3., 1., 1., profile)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        data = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(data, dtype=np.uint8).reshape(height, width, 4)[::-1, :, :3]

    quiet = draw(16, 1/24)
    assert quiet[height//2, width//2].max() == 0
    zone = np.s_[height//2-8:height//2+8, width//2+45:width//2+94, :]
    assert quiet[zone].max() > 75 and not np.array_equal(quiet[zone], sky[zone])
    hole = draw(3, 1/24)
    assert hole.mean() > quiet.mean() and hole[height//2, width//2].max() < 10
    pulse = draw(5, 1/12)
    assert not np.array_equal(pulse, draw(5, 1/12, phase=.7))
    compact = []
    for kind in (5, 6):
        first = draw(kind, .35, phase=0.)
        second = draw(kind, .35, phase=.3)
        core = np.s_[height//2-48:height//2+48, width//2-48:width//2+48]
        assert first[core].std() > 18
        assert np.abs(first[core].astype(float)-second[core]).mean() > 5
        assert np.array_equal(first, draw(kind,.35,phase=1.)) or np.abs(
            first.astype(float)-draw(kind,.35,phase=1.)).mean() < .03
        compact += [first,second]
    flare = []
    for seconds in (0., 3.5, 4.5, 8.):
        GL.glUniform2f(loc("clock_time"), 9018., seconds)
        flare.append(draw(15,.35,.16,2800.,phase=.25))
    assert np.abs(flare[1].astype(float)-flare[0]).max()>65
    Image.fromarray(np.vstack([np.hstack(compact), np.hstack(flare)])).save(output / "compact.png")
    GL.glUniform2f(loc("clock_time"), 9018., 5.)
    brown = draw(2, .22, .1, 1250)
    assert brown[:,:,0].mean() > brown[:,:,2].mean()
    giant = draw(1, .22, .1, 200)
    assert giant[:,width//2:].mean() > giant[:,:width//2].mean()
    crab = draw(8, .39, profile=1054.)
    ring = draw(8, .39, profile=1987.145)
    assert crab.mean() > ring.mean() > .2
    disk = draw(7, .39)
    assert np.array_equal(disk, draw(7, .39)) and disk.mean() > 1.
    frames = [hole, pulse, brown, giant, disk, crab, ring, draw(6, 1/12)]
    sheet = np.vstack([np.hstack(frames[:4]), np.hstack(frames[4:])])
    Image.fromarray(sheet).save(output / "stellar-systems.png")
    # Resolve representative planet materials at identical scales and phases.
    # A synchronous surface follows the host even if the free spin changes.
    def planet(look, temp, seed, phase=.4, star=2566.):
        GL.glUniform4f(loc("planet_axis[0]"), 0,1,0,seed)
        GL.glUniform4f(loc("appearance[0]"), *look)
        GL.glUniform1f(loc("host_temp"),star)
        return draw(1, .425, .0092, temp, phase)

    b = planet((1,.12,0,.96),398,13)
    assert np.array_equal(b,planet((1,.12,0,.96),398,13,.8))
    free = planet((1,.12,0,0),398,13)
    assert not np.array_equal(free,planet((1,.12,0,0),398,13,.8))
    def redness(image):
        return image[:,:,0].mean()/image[:,:,2].mean()
    assert redness(b) > redness(planet((1,.12,0,.96),398,13,star=5772.))
    h = planet((3,.65,.04,.82),172,19)
    assert h.mean() > 1.6*b.mean()
    blue = planet((8,.28,.58,.9),1200,55,star=5050.)
    assert redness(blue)<.6
    frames = [b,planet((1,.24,0,.95),340,14),planet((1,.30,.04,.94),286,15),
              planet((1,.32,.12,.92),250,16),planet((3,.45,.06,.90),218,17),
              planet((3,.55,.05,.87),197,18),h,blue]
    Image.fromarray(np.vstack([np.hstack(frames[:4]),np.hstack(frames[4:])])).save(output / "exoplanets.png")
    GL.glDeleteTextures([background])
    GL.glDeleteProgram(shader)


def check_turtles(root, width, height, output):
    shader = program(root, "turtles")
    GL.glUseProgram(shader)
    loc = lambda name: GL.glGetUniformLocation(shader, name)
    GL.glUniform2f(loc("viewport"), width, height)
    GL.glUniform1f(loc("seconds"), 1.35)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    sky = np.zeros((height, width, 3), np.uint8)
    sky[height//3:height*2//3, width//3:width*2//3, 0] = 55
    web = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, sky)
    GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
    GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR_MIPMAP_LINEAR)

    def draw(depth, light=1., stanza=0):
        GL.glUniform1i(loc("stanza"), stanza)
        GL.glUniform1f(loc("depth"), depth)
        GL.glUniform1f(loc("light"), light)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        data = GL.glReadPixels(0, 0, width, height, GL.GL_RGB, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(data, np.uint8).reshape(height, width, 3)[::-1]

    # The chart moves from full frame into the pearl above the first shell.
    assert np.array_equal(draw(0), sky[::-1])
    first = draw(1)
    assert first[round(height*.28), width//2, 0] > 100
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, width, height, GL.GL_RGB,
                       GL.GL_UNSIGNED_BYTE, np.zeros_like(sky))
    GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
    stack, last = draw(4.5), draw(100)
    # Even the final stop has bright scutes across the lower centre.
    bottom = np.s_[-height//8:, width//3:2*width//3, :]
    for layer in (first, stack, last):
        assert layer[bottom].mean() > 60
        assert np.count_nonzero(layer[bottom].max(axis=2) > 155) > width
    assert last[height//2:height*2//3, width//3:width*2//3].mean() > 45
    assert np.abs(draw(50.0001).astype(float)-draw(49.9999)).mean() < 2.
    assert not draw(100, 0.).any()
    # Neighbouring pearls contract about the stack's vanishing point.
    # Isolate the faster layer above the shell and away from the chart.
    start, end = draw(97), draw(98.75)
    y, x = np.nonzero(start[:height//5, :, 2] > 100)
    factor = 2**(-1.75*.105*1.27)
    xx = np.rint(width*.5 + (x-width*.5)*factor).astype(int)
    yy = np.rint(height*.295 + (y-height*.295)*factor).astype(int)
    assert len(x) > 8 and end[yy, xx, 2].mean() > end[y, x, 2].mean() + 9
    # The single closing line rests on the last shell above another pearl.
    closing = draw(100, stanza=7)
    upper = np.s_[:height*2//5, width*2//5:width*3//5]
    assert closing[upper].mean() < last[upper].mean()
    assert closing[bottom][:,:,2].mean() > closing[bottom][:,:,0].mean() + 30
    # At each side of the far toes, the illuminated horizon must already
    # be above the feet. The former screen-space circle fell below them.
    for sign in (-1, 1):
        x = round(width / 2 + sign * .41 * height)
        limb = closing[height//2:height*4//5, x, 1]
        assert limb.max() > 200 and .14 < limb.argmax() / height < .20
    # The courtship panel has a pair in profile. A high-frequency change
    # between the faces distinguishes the flutter from their slow bobbing.
    def duet(seconds):
        GL.glUniform1f(loc("seconds"), seconds)
        return draw(100, stanza=8).astype(float)

    idle, left, right = duet(.4), duet(1.4), duet(5.4)
    for x in (width//4, 3*width//4):
        assert idle[height//2-16:height//2+8, x-18:x+18].mean() > 40
    hands = np.s_[height//2-22:height//2+20, width//2-24:width//2+24]
    assert np.abs(left[hands]-right[hands]).mean() > 8
    assert np.abs(duet(1.5)[hands]-left[hands]).mean() > 5
    GL.glUniform1f(loc("seconds"), 1.35)
    Image.fromarray(np.hstack([draw(1), stack, last])).save(output / "turtles.png")
    GL.glDeleteProgram(shader)

    # No downloadable textures or geometry in this fixture. Verify the
    # fallback illustrations, accelerated weather and dark text area.
    shader = program(root, "epilogue")
    GL.glUseProgram(shader)
    GL.glUniform2f(loc("viewport"), width, height)
    GL.glUniform4f(loc("u_weather[0]"), 42., 256., 121., 1.)
    verses = []
    for i in range(1, 7):
        GL.glUniform1f(loc("seconds"), 1.35)
        GL.glUniform4f(loc("u_weather[1]"), .39, .23, .42, .16)
        scene = draw(100, stanza=i)
        assert scene[height*2//5:height*3//5].mean() < 54
        assert scene.max() > 60
        assert not draw(100, 0., i).any()
        GL.glUniform1f(loc("seconds"), 7.5)
        GL.glUniform4f(loc("u_weather[1]"), 2.1, 3.1, 1.8, .68)
        assert np.abs(scene.astype(float)-draw(100, stanza=i)).mean() > .25, i
        verses.append(scene)
    Image.fromarray(np.vstack([np.hstack(verses[:3]), np.hstack(verses[3:])])).save(output / "poem.png")
    GL.glDeleteTextures([web])
    GL.glDeleteProgram(shader)


def check_landing(root, width, height):
    # A triangular panel standing upright on the landing plane. Run the same
    # depth and premultiplied blending passes as the NASA lander.
    shader = program(root / "gpu", "spacecraft")
    GL.glUseProgram(shader)
    loc = lambda n: GL.glGetUniformLocation(shader, n)
    GL.glUniform2f(loc("u_angles"), .6, .105)
    GL.glUniform2f(loc("u_scale"), .95 * height / width, .95)
    GL.glUniform1f(loc("u_floor"), -.6)
    vao, buf = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
    GL.glBindVertexArray(vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, buf)
    panel = np.array([[-.3,-.6,0], [.3,-.6,0], [0,.3,0]], dtype=np.float32)
    GL.glBufferData(GL.GL_ARRAY_BUFFER, panel.nbytes, panel, GL.GL_STATIC_DRAW)
    GL.glEnableVertexAttribArray(0)
    GL.glVertexAttribPointer(0, 3, GL.GL_FLOAT, False, 12, None)
    GL.glVertexAttrib3f(1, 0., 0., 1.)
    GL.glVertexAttrib4f(3, 1., .7, .1, -1.)
    GL.glEnable(GL.GL_DEPTH_TEST)
    GL.glDepthMask(True)
    GL.glDepthFunc(GL.GL_LESS)
    GL.glEnable(GL.GL_BLEND)
    GL.glBlendFunc(GL.GL_ONE, GL.GL_ONE_MINUS_SRC_ALPHA)
    GL.glClear(GL.GL_DEPTH_BUFFER_BIT)

    def draw(mode):
        GL.glUniform1i(loc("u_pass"), mode)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        rgb = GL.glReadPixels(0, 0, width, height, GL.GL_RGB, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(rgb, dtype=np.uint8).reshape(height, width, 3)

    terrain = draw(1)
    assert terrain[:height//3].mean() > 65 and terrain[-height//6:].max() == 0
    shadow = draw(2)
    assert np.count_nonzero(shadow[:,:,0] < terrain[:,:,0] // 2) > 200
    assert np.array_equal(shadow, draw(2)), "overlapping triangles should cast a single shadow"
    landed = draw(3)
    assert landed[height//2,width//2,0] > 210
    # On the real Moon map the terrain pass is already complete. The signed
    # site camera looks along -Z at the foot of the model in local coordinates.
    GL.glUniform1i(loc("u_on_map"), 1)
    GL.glUniform3f(loc("u_site_eye"), 0., .65, 2.2)
    GL.glUniformMatrix3fv(loc("u_site_axes"), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniform2f(loc("u_half_fov"), .65, .5)
    GL.glClearColor(.4, .4, .4, 1.)
    GL.glClear(GL.GL_COLOR_BUFFER_BIT | GL.GL_DEPTH_BUFFER_BIT)
    on_map = draw(3)
    assert on_map[height//2,width//2,0] > 210
    assert np.abs(on_map[0,0].astype(float) - 102).max() < 2
    GL.glDisable(GL.GL_BLEND)
    GL.glDisable(GL.GL_DEPTH_TEST)
    GL.glDeleteBuffers(1, [buf])
    GL.glDeleteVertexArrays(1, [vao])
    GL.glDeleteProgram(shader)


def check_catalog_stars(root, width, height):
    star_root = root / "gpu" / "sky"
    shader = program(star_root, "stars")
    GL.glDeleteProgram(program(root / "gpu", "nucleus"))
    check_landing(root, width, height)
    GL.glUseProgram(shader)
    loc = lambda name: GL.glGetUniformLocation(shader, name)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniform2f(loc("u_fov"), .65, .65)
    GL.glUniform2f(loc("u_viewport"), width, height)
    GL.glUniform1f(loc("u_pixel_ratio"), 1.0)
    GL.glUniform1f(loc("u_exposure"), 1.0)
    GL.glUniform1f(loc("u_detail_cutoff"), 2.6)
    vao = GL.glGenVertexArrays(1)
    buf = GL.glGenBuffers(1)
    GL.glBindVertexArray(vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, buf)
    for index in range(2):
        GL.glEnableVertexAttribArray(index)
        GL.glVertexAttribPointer(index, 4, GL.GL_FLOAT, False, 32, ctypes.c_void_p(16 * index))
        GL.glVertexAttribDivisor(index, 1)
    GL.glDisable(GL.GL_DEPTH_TEST)
    GL.glDisable(GL.GL_BLEND)

    stars = np.array([[0.0, 0.0, -1.0, 5.0, 1.0, 0.0, 0.0, 0.0],
                      [0.24, 0.0, -(1.0 - .24**2)**.5, 50.0, 0.0, 0.0, 1.0, 0.0]], dtype=np.float32)

    def draw(eye, count, uniforms=loc):
        GL.glUniform3f(uniforms("u_eye"), *eye)
        GL.glBufferData(GL.GL_ARRAY_BUFFER, stars.nbytes, stars, GL.GL_DYNAMIC_DRAW)
        GL.glClearColor(0.0, 0.0, 0.0, 0.0)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT)
        GL.glDrawArraysInstanced(GL.GL_TRIANGLE_STRIP, 0, 4, count)
        rgb = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        return np.frombuffer(rgb, dtype=np.uint8).reshape(height, width, 4)[:, :, :3] / 255.0

    def x_centroid(frame, channel):
        weights = frame[:, :, channel].sum(axis=0)
        return (weights * np.arange(width)).sum() / weights.sum()

    origin = (0.0, 0.0, 0.0)
    before, after = draw(origin, 2), draw((.6, 0.0, 0.0), 2)
    near_shift = x_centroid(before, 0) - x_centroid(after, 0)
    far_shift = x_centroid(before, 2) - x_centroid(after, 2)
    assert near_shift > 6 * far_shift > 0, (near_shift, far_shift)
    # A dense cloud between two stars should only redden the far one.
    saved = stars.copy()
    stars[:] = [[0,0,-1,120,1,1,1,0],[0,0,-1,240,1,1,1,0]]
    eye = (0,0,-100)
    clear = draw(eye,2)
    near = draw(eye,1)
    GL.glUniformMatrix3fv(loc("u_galactic"),1,False,np.eye(3,dtype=np.float32))
    atlas = np.zeros((80,1,1),np.uint8)
    atlas[9:11] = 255
    volume = GL.glGenTextures(1)
    GL.glBindTexture(GL.GL_TEXTURE_3D,volume)
    GL.glPixelStorei(GL.GL_UNPACK_ALIGNMENT,1)
    GL.glTexImage3D(GL.GL_TEXTURE_3D,0,GL.GL_R8,1,1,80,0,GL.GL_RED,GL.GL_UNSIGNED_BYTE,atlas)
    GL.glTexParameteri(GL.GL_TEXTURE_3D,GL.GL_TEXTURE_MIN_FILTER,GL.GL_LINEAR)
    GL.glUniform1i(loc("u_absorb"),1)
    assert np.array_equal(near,draw(eye,1))
    shaded = draw(eye,2)
    assert shaded[:,:,2].sum() < shaded[:,:,0].sum() < clear[:,:,0].sum()
    GL.glUniform1i(loc("u_absorb"),0)
    GL.glDeleteTextures([volume])
    stars[:] = saved
    energies = []
    for shift in np.linspace(0.0, 0.9, 10):
        stars[0, 0] = shift * 2.0 * .65 / width
        display = draw(origin, 1)[:, :, 0]
        linear = -np.log1p(-display**2.2)
        energies.append(linear.sum())
    assert max(energies) - min(energies) < 0.035, energies

    # Two unselected stars should both gain tinted animated surfaces. Under
    # frame pressure the same batch must return to its cheap point path.
    GL.glUniform1f(loc("u_exposure"), 500.0)
    disks = draw(origin, 2)
    GL.glUniform2f(loc("u_solar_clock"), 0.0, 1.0)
    animated = draw(origin, 2)
    for channel in [0, 2]:
        plane = disks[:, :, channel]
        assert np.count_nonzero(plane > .2) > 20
        assert np.count_nonzero(abs(plane - animated[:, :, channel]) > .01) > 4
    GL.glUniform1f(loc("u_detail_cutoff"), 12.0)
    reduced = draw(origin, 2)
    GL.glUniform2f(loc("u_solar_clock"), 0.0, 2.0)
    assert np.array_equal(reduced, draw(origin, 2))
    assert not np.array_equal(disks, reduced)
    GL.glUniform1f(loc("u_detail_cutoff"), 2.6)
    GL.glUniform1f(loc("u_exposure"), 1.0)

    # At this range the absolute float32 positions coincide. The supplied
    # local ray still centers the sprite until the resolved disk takes over.
    stars[0, :4] = [0.0, 0.0, -1.0, 5.0]
    GL.glUniform4f(loc("u_target"), *stars[0, :4])
    GL.glUniform3f(loc("u_target_ray"), 0.0, 0.0, -1e-9)
    at_star = (0.0, 0.0, -5.0)
    assert abs(x_centroid(draw(at_star, 1), 0) - (width - 1) / 2) < 0.1
    GL.glUniform3f(loc("u_target_ray"), *origin)
    assert not draw(at_star, 1).any()

    stars[0] = [0.0, 0.0, 0.0, -1.0, 1.0, .95, .83, 4.83]
    assert not draw(origin, 1).any()
    assert not draw(at_star, 1).any()
    assert draw((0.0, 0.0, 5.0), 1).any()

    # The dense center of a cluster should brighten without flattening to white.
    stars[:] = [0., 0., -1., 10., 1., .95, .83, -1.]
    GL.glEnable(GL.GL_BLEND)
    GL.glBlendFunc(GL.GL_ONE, GL.GL_ONE_MINUS_SRC_COLOR)
    single = draw(origin, 1)
    pair = draw(origin, 2)
    assert single.max() < pair.max() < 1.
    assert np.allclose(pair, 1. - (1. - single)**2, atol=2/255)

    # Reuse the instance buffer to check tangent-plane projection, atlas
    # indexing, edge feathering and occultation by a resolved photosphere.
    fields = program(star_root, "nebula")
    GL.glUseProgram(fields)
    uniform = lambda name: GL.glGetUniformLocation(fields, name)
    axes = np.array([[0, -1, 0], [0, 0, 1], [-1, 0, 0]], dtype=np.float32)
    GL.glUniformMatrix3fv(uniform("u_axes"), 1, False, axes)
    GL.glUniform2f(uniform("u_fov"), .1, .1)
    GL.glUniform3f(uniform("u_sun"), 1., 0., 0.)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    atlas = np.zeros((48, 64, 3), np.uint8)
    atlas[16:32, 32:48, 1] = 255
    tex = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, atlas)
    stars[0] = [1., 0., 0., 100., .1, 6., 0., 0.]
    for radius, visible in [(0., True), (.06, False)]:
        GL.glUniform1f(uniform("u_sun_radius"), radius)
        field = draw(origin, 1, uniform)
        assert (field[height // 2, width // 2, 1] > .65) == visible
        assert field[height // 2, 0, 1] == 0
        assert field[height // 2, 5 * width // 6, 1] > .12
    GL.glDeleteTextures([tex])

    # The last Hubble tile must cover a brighter parent field, even in dust lanes.
    GL.glBlendFunc(GL.GL_ONE, GL.GL_ONE_MINUS_SRC_ALPHA)
    GL.glUniform2f(uniform("u_grid"), 6., 6.)
    GL.glUniform1f(uniform("u_sun_radius"), 0.)
    atlas = np.zeros((96, 96, 3), np.uint8)
    atlas[16:32, :16, 1] = 255
    atlas[80:, 80:, 0] = 32
    tex = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, atlas)
    stars[1] = stars[0]
    stars[1, 5] = 35.
    assert draw(origin, 1, uniform)[height // 2, width // 2, 1] > .65
    center = draw(origin, 2, uniform)[height // 2, width // 2]
    assert np.allclose(center, [32 / 255, 0., 0.], atol=2 / 255), center
    GL.glDisable(GL.GL_BLEND)
    GL.glDeleteTextures([tex])
    GL.glDeleteProgram(fields)

    check_galaxy_rendering(star_root, width, height, stars, axes, draw, x_centroid)
    GL.glDeleteBuffers(1, [buf])
    GL.glDeleteVertexArrays(1, [vao])
    GL.glDeleteProgram(shader)


def check_galaxy_rendering(star_root, width, height, stars, axes, draw, x_centroid):
    # Sample a warm disk face-on and edge-on, then an isolated dust cube.
    cosmos = program(star_root, "cosmos")
    GL.glVertexAttrib4f(2, 1., 1.1, .2, .8)
    GL.glUseProgram(cosmos)
    loc = lambda name: GL.glGetUniformLocation(cosmos, name)
    identity = np.eye(3, dtype=np.float32)
    GL.glUniformMatrix3fv(loc("u_galactic"), 1, False, identity)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, identity)
    GL.glUniform2f(loc("u_fov"), .6, .6)
    GL.glUniform2f(loc("u_viewport"), width, height)
    stars[0] = [0., 0., 0., 16800., 0., 0., 0., 0.]
    disk = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                   np.full((16, 16, 3), [135, 0, 0], np.uint8))
    GL.glActiveTexture(GL.GL_TEXTURE1)
    dust = GL.glGenTextures(1)
    GL.glBindTexture(GL.GL_TEXTURE_3D, dust)
    GL.glTexParameteri(GL.GL_TEXTURE_3D, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR)
    GL.glTexImage3D(GL.GL_TEXTURE_3D, 0, GL.GL_R8, 8, 8, 8, 0, GL.GL_RED,
                    GL.GL_UNSIGNED_BYTE, np.full((8, 8, 8), 90, np.uint8))
    GL.glUniform1i(loc("u_dust"), 1)
    face = draw((0, 0, 38000), 1, loc)
    assert face[height // 2, width // 2, 0] > .5
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
    edge = draw((-38000, 0, 0), 1, loc)
    assert 0 < edge.sum() < face.sum() * .45

    # The bright portion of an oblique arm sprite should taper even when
    # the eye is close to the disk. A flat 4x4 block exposes quad interpolation.
    a = np.deg2rad(22)
    oblique = np.array([[1, 0, 0], [0, np.sin(a), np.cos(a)],
                        [0, -np.cos(a), np.sin(a)]], np.float32)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, oblique)
    GL.glUniform1i(loc("u_mode"), 2)
    for i in range(2):
        GL.glDisableVertexAttribArray(i)
    camera = oblique[2] * 6500.
    points = draw(camera, 12000, loc)
    peak = points[:, :, 0]
    blocks = np.lib.stride_tricks.sliding_window_view(peak, (4, 4))
    assert peak.max() > .1 and not (blocks.min(axis=(2, 3)) > .065).any()
    GL.glUniform1f(loc("u_animation"), 2.)
    glints = draw(camera, 12000, loc)
    assert .01 < np.abs(points - glints).sum() / points.sum() < .5
    GL.glUniform1f(loc("u_rotation"), 1.57)
    turned = draw(camera, 12000, loc)
    assert np.abs(turned - glints).sum() > .75 * glints.sum()
    GL.glUniform1f(loc("u_rotation"), 0.)
    for i in range(2):
        GL.glEnableVertexAttribArray(i)
    GL.glUniform1i(loc("u_mode"), 0)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, identity)

    # Sagittarius has much lower surface brightness than the old generic
    # dwarf profile. Check the motion flag independently of morphology.
    stars[0] = [0., 10000., -24000., 10348., 1.78, 1.2, 3., -1.]
    camera = (0, 10000, -717)
    dwarf = draw(camera, 1, loc)
    stars[0, 6] = 4.
    sgr = draw(camera, 1, loc)
    assert .005 < sgr.sum() / dwarf.sum() < .2 and sgr.max() > .10
    GL.glUniform3f(loc("u_m31_shift"), 3000., 0., 0.)
    shifted = draw(camera, 1, loc)
    assert x_centroid(shifted, 0) - x_centroid(sgr, 0) > 30.
    GL.glUniform3f(loc("u_m31_shift"), 0., 0., 0.)

    check_neighbor_profiles(stars, camera, draw, loc)

    # A distant dwarf crossing the eye plane must never inherit the
    # full-screen quad used for volumes containing the camera.
    eye = (0, 0, 38000)
    stars[0] = [500000., 0., eye[2], 100., 0., 0., 3., 0.]
    for angle in (0., 0.01, -0.01, -0.02, -0.05, -30., -60., -90., 90.):
        c, s = np.cos(np.deg2rad(angle)), np.sin(np.deg2rad(angle))
        basis = np.array([[c, 0, -s], [0, 1, 0], [s, 0, c]], np.float32)
        GL.glUniformMatrix3fv(loc("u_axes"), 1, False, basis)
        blue = draw(eye, 1, loc)[:, :, 2]
        lit = np.count_nonzero(blue > .01)
        assert lit <= 36, (angle, lit, blue.max())
        if angle in (-60., -90.):
            assert blue.max() > .3
        else:
            assert lit == 0, (angle, lit)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
    GL.glUniform1i(loc("u_mode"), 1)
    assert draw((-200, 0, 0), 1, loc).mean() > .04
    GL.glDeleteTextures([disk, dust])
    GL.glActiveTexture(GL.GL_TEXTURE0)
    GL.glDeleteProgram(cosmos)


def check_neighbor_profiles(stars, camera, draw, loc):
    # Distinct density fields use the same ray marcher. An isolated red tile
    # must not contaminate Leo A's blue tile, or the other way around.
    GL.glActiveTexture(GL.GL_TEXTURE2)
    atlas = np.zeros((64, 96, 3), np.uint8)
    atlas[:32, :32, 0] = 180
    atlas[32:, 32:64, 1] = 180
    model = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, atlas)
    GL.glUniform1i(loc("u_neighbors"), 2)
    stars[0, 6] = 5.
    m31 = draw(camera, 1, loc)
    stars[0, 6] = 9.
    leo = draw(camera, 1, loc)
    assert m31[:, :, 0].sum() > m31[:, :, 2].sum() > 0
    assert leo[:, :, 2].sum() > leo[:, :, 0].sum() > 0
    stars[0, 6:] = [20., .02]
    GL.glVertexAttrib4f(2, 0, 10., -24., 10.348)
    gas = draw(camera, 1, loc)
    assert 0 < gas.max() < .12
    assert not draw((0, 10000, 4e6), 1, loc).any()

    saved = stars[0].copy()
    stars[0] = [0,0,-300,100,0,0,23,0]
    GL.glVertexAttrib4f(2,80,80,80,70)
    clouds = draw((0,0,-120),1,loc)
    assert clouds.max() > .08
    assert not draw((0,0,2000),1,loc).any()
    stars[0] = [0,0,-92e6,2.3e6,0,0,28,2300]
    plasma = draw((0,0,-87e6),1,loc)
    assert plasma[:,:,2].sum() > plasma[:,:,0].sum() > 0
    assert not draw((0,0,1e6),1,loc).any()
    stars[0] = saved

    # The web uses Mpc internally. Groups are warm, filaments blue and
    # suppressed while the camera is still near the Local Group.
    GL.glUniform1i(loc("u_mode"), 4)
    GL.glVertexAttrib4f(3, 0., 0., 60., 3.)
    group = draw((0., 0., 250e6), 1, loc)
    assert group[:, :, 0].max() > group[:, :, 2].max() > 0
    GL.glVertexAttrib4f(3, 0., 0., 60., -.9)
    filament = draw((0., 0., 250e6), 1, loc)
    assert filament[:, :, 2].max() > filament[:, :, 0].max() > 0
    assert not draw((0., 0., 1e6), 1, loc).any()
    GL.glVertexAttrib4f(3, 0., 0., 60., -1.9)
    violet = draw((0., 0., 250e6), 1, loc)
    r, g, b = violet.max(axis=(0, 1))[:3]
    assert b > r > g > 0 and r > filament[:, :, 0].max()
    GL.glUniform1i(loc("u_mode"), 0)

    # An extended-catalog object should remain visible from its own
    # neighborhood even beyond the distance fade of the Local Group.
    stars[0] = [0., 10000., -18312000., 8371., 0., .8, 30., 523.]
    GL.glVertexAttrib4f(2, .9, 0., .33, .55)
    close = (0., 10000., -18312000. + 8371. * 2.25)
    flocculent = draw(close, 1, loc)
    stars[0, 6] = 32.
    spiral = draw(close, 1, loc)
    assert flocculent.max() > .3 and spiral.max() > .3
    assert np.abs(flocculent - spiral).sum() > .08 * spiral.sum()
    GL.glVertexAttrib4f(2, 1., 1.1, .2, .8)
    GL.glDeleteTextures([model])
    GL.glActiveTexture(GL.GL_TEXTURE1)


def check_moon_view(root, width, height):
    sky = program(root, "sky")
    GL.glUseProgram(sky)
    loc = lambda name: GL.glGetUniformLocation(sky, name)
    GL.glUniformMatrix3fv(loc("u_inertial_from_fixed"), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniformMatrix3fv(loc("u_lunar_basis"), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniform2f(loc("u_fov"), width / (1.9 * height), 1 / 1.9)
    GL.glUniform3f(loc("u_moon"), -384400.0, 0.0, 0.0)
    GL.glUniform3f(loc("u_lunar_sun"), -150e6, 0.0, 0.0)
    GL.glUniform3f(loc("u_lunar_earth"), 384400.0, 0.0, 0.0)
    GL.glUniform1i(loc("u_moon_view"), 1)
    GL.glUniform1i(loc("u_moon_only"), 1)
    GL.glUniform1i(loc("u_has_lunar_albedo"), 1)
    GL.glUniform1i(loc("u_lunar_albedo"), 4)
    GL.glActiveTexture(GL.GL_TEXTURE4)
    colors = np.zeros((32, 128, 3), dtype=np.uint8)
    colors[:, :78, :] = [212, 79, 47]
    colors[:, 78:, :] = [52, 111, 211]
    albedo = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, colors)

    def center(axes, eye, phase):
        GL.glUniformMatrix3fv(loc("u_camera_basis"), 1, False, np.asarray(axes, dtype=np.float32))
        GL.glUniform3f(loc("u_moon_eye"), *eye)
        GL.glUniform1f(loc("u_moon_phase"), phase)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        return np.frombuffer(GL.glReadPixels(width // 2, height // 2, 1, 1,
            GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), dtype=np.uint8)[:3]

    face = [[0, 1, 0], [0, 0, 1], [1, 0, 0]]
    side = [[-1, 0, 0], [0, 0, 1], [0, 1, 0]]
    dark = center(face, [1.7, 0, 0], 1.0)
    near = center(face, [1.02, 0, 0], 0.0)
    rotated = center(side, [0, 1.02, 0], 0.0)
    assert near[0] * .15 < dark[0] < near[0] / 3, (dark, near)
    assert near[0] > 190 and rotated[2] > 190, (near, rotated)

    # The Earth uses the cached map tiles and sits behind the separately
    # composited Moon when the three centers align on this viewing ray.
    GL.glUniform1i(loc("u_sky_eye_override"), 1)
    GL.glUniform1i(loc("u_moon_only"), 0)
    GL.glUniform1f(loc("u_opacity"), 1)
    GL.glUniform2i(loc("u_earth_tiles"), 1, 1)
    GL.glUniform1i(loc("u_earth_west"), 0)
    GL.glUniform1i(loc("u_earth_east"), 0)
    GL.glUniform1i(loc("u_stars"), 3)
    GL.glUniform3f(loc("u_sky_eye"), -387400.0, 0, 0)
    GL.glUniform3f(loc("u_sun"), 0, 149_597_870.7, 0)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    earth = texture(GL.GL_RGBA8, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE,
                    np.full((2, 2, 4), [38, 180, 72, 255], dtype=np.uint8))
    GL.glActiveTexture(GL.GL_TEXTURE3)
    stars = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, np.zeros((2, 2, 3), dtype=np.uint8))
    toward_earth = [[0, -1, 0], [0, 0, 1], [-1, 0, 0]]
    visible = center(toward_earth, [1.7, 0, 0], 0.0)
    assert visible[1] > 150, visible
    GL.glUniform1i(loc("u_moon_only"), 1)
    GL.glUniform3f(loc("u_moon_eye"), -1.7, 0, 0)
    GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
    covered = np.frombuffer(GL.glReadPixels(width // 2, height // 2, 1, 1,
        GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), dtype=np.uint8)[:3]
    assert covered[1] < 130, covered

    GL.glDeleteTextures([albedo, earth, stars])
    GL.glDeleteProgram(sky)


def check_stellar_surfaces(loc, draw, width, height, output):
    # One hot white dwarf and one cool giant. Verify the physical profile
    # changes contrast and the periodic flux reaches the resolved pass.
    GL.glUniform3f(loc("u_star_tint"), 1., .72, .43)
    GL.glUniform4f(loc("u_surface_star"), 160., 3800., .7, 1.)
    bright = draw([])
    GL.glUniform4f(loc("u_surface_star"), 160., 3800., .7, .45)
    dim = draw([])
    GL.glUniform4f(loc("u_surface_star"), .0081, 25369., .7, 1.)
    compact = draw([])
    region = np.s_[height//2-12:height//2+12, width//2-12:width//2+12, 0]
    assert bright[region].mean() > 1.8 * dim[region].mean()
    assert bright[region].std() > compact[region].std() + 1
    GL.glUniform1i(loc("u_binary"), 1)
    def pair(offset, first, second):
        for i, (tint, side) in enumerate([(first, -offset), (second, offset)]):
            direction = np.array([-1., side, 0.])
            GL.glUniform4f(loc(f"u_pair_disk[{i}]"), *(direction/np.linalg.norm(direction)), .115)
            GL.glUniform4f(loc(f"u_pair_color[{i}]"), *tint, 0.)
            GL.glUniform4f(loc(f"u_pair_surface[{i}]"), 1., 5800., .6, 1.)
        return draw([])
    blue, red = (.42, .62, 1.), (1., .48, .16)
    frame = pair(.21, blue, red)
    Image.fromarray(np.flipud(frame)).save(output / "binary-disks.png")
    line = frame[height//2, :, :3].astype(int)
    assert (line[:, 2] - line[:, 0]).max() > 40 and (line[:, 0] - line[:, 2]).max() > 40
    for front, back, channel in [(blue, red, 2), (red, blue, 0)]:
        pixel = pair(0., front, back)[height//2, width//2]
        assert int(pixel[channel]) > int(pixel[2-channel]) + 30, "Incorrect occultation"
    GL.glUniform1i(loc("u_binary"), 0)
    GL.glUniform4f(loc("u_surface_star"), 0., 0., 0., 0.)


def check_vega(loc, draw, width, height, output):
    pole = np.array([-.22051923, .49081531, -.84289464])
    edge = np.cross(pole, [0., 0., 1.])
    edge /= np.linalg.norm(edge)
    across = np.cross(pole, edge)
    GL.glUniform1i(loc("u_vega"), 1)
    GL.glUniform1f(loc("u_sky_brightness"), 0.)
    GL.glUniform3f(loc("u_star_tint"), .72, .81, 1.)
    GL.glUniform4f(loc("u_surface_star"), 2.62, 9360., .65, 1.)
    GL.glUniform2f(loc("u_fov"), .6*width/height, .6)

    def view(camera, up, radius):
        axes = np.asarray([np.cross(up, camera), up, camera], np.float32)
        GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
        GL.glUniform3f(loc("u_sun_direction"), *-camera)
        GL.glUniform3f(loc("u_vega_au"), *(-camera*radius))
        GL.glUniform1i(loc("u_tinted_star"), radius < 1.)
        GL.glUniform1f(loc("u_sun_radius"), .19 if radius < 1. else 0.)
        return draw([])[:, :, :3]

    face, side = view(pole, across, .07), view(edge, pole, .07)
    belt, plane = view(pole, across, 390.), view(edge, pole, 390.)
    sheet = np.vstack((np.hstack((face, side)), np.hstack((belt, plane))))
    Image.fromarray(sheet).save(output / "vega.png")
    y, x = height//2, width//2
    patch = np.s_[y-9:y+9, x-9:x+9, :]
    hot = face[patch].mean(axis=(0, 1))
    cool = side[patch].mean(axis=(0, 1))
    assert hot[2] > cool[2]*1.1 and hot[2]/hot[0] > cool[2]/cool[0]+.03, (hot, cool)
    assert (side[y,:,0] > 70).sum() > (side[:,x,0] > 70).sum()*1.07
    profile = belt[y, x:].astype(float).mean(axis=1)
    assert profile[90] > profile[50] > profile[0] and profile[27] > profile[50]
    assert plane[y, x+95].mean() > plane[y+30, x+95].mean()+40
    GL.glUniform1i(loc("u_vega"), 0)
    GL.glUniform1f(loc("u_sky_brightness"), 1.)


def check_galactic_band(loc, draw, width, height):
    # Look down the Galactic plane, with Galactic north at the top.
    def ecliptic(x, y, z):
        return np.array([x, .917482*y + .397777*z, .917482*z - .397777*y])
    center = ecliptic(-.05487556, -.87343709, -.48383502)
    north = ecliptic(-.86766615, -.19807637, .45598378)
    axes = np.array([np.cross(center, north), north, -center], np.float32)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
    GL.glUniform1f(loc("u_sun_radius"), 0.0)
    GL.glUniform2f(loc("u_fov"), 1.2, .9)
    base = draw([])
    assert np.ptp(base[:, :, 0]) == 1, "Expected one code value of dither"
    assert np.array_equal(base, draw([])), "Dither flickers at rest"
    GL.glActiveTexture(GL.GL_TEXTURE1)
    band = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                   np.full((4, 8, 3), [200, 80, 45], dtype=np.uint8))
    GL.glUniform1i(loc("u_band"), 1)
    GL.glUniform1i(loc("u_has_band"), 1)
    detail = draw([])
    difference = detail[:, width // 2, 0].astype(int) - base[:, width // 2, 0]
    assert difference[height // 2] > 20
    # The 8192 x 1536 strip covers +/-33.75 degrees. At latitude 20
    # degrees we should still be inside the unfeathered part of the strip.
    interior = int(height / 2 * (1.0 + np.tan(np.deg2rad(20)) / .9))
    assert difference[interior] > 20
    assert difference[0] == difference[-1] == 0
    assert np.max(np.abs(np.diff(difference))) <= 3, "Hard edge along Galactic band"
    GL.glDeleteTextures([band])
    # A narrow dust lane between two brighter ridges should gain contrast
    # against its neighborhood at the same camera exposure.
    GL.glUniform1f(loc("u_sky_brightness"), .72)
    GL.glUniform2f(loc("u_fov"), .16, .12)
    stripes = np.full((192,1024,3), 64, dtype=np.uint8)
    stripes[:,500:524] = 84
    stripes[:,508:516] = 54
    band = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, stripes)
    baseline = draw([])[height//2,:,0].astype(float)
    GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR_MIPMAP_LINEAR)
    GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
    enhanced = draw([])[height//2,:,0].astype(float)
    assert np.ptp(enhanced) > np.ptp(baseline)+3, (np.ptp(enhanced), np.ptp(baseline))
    GL.glDeleteTextures([band])
    # Metering lifts faint detail and preserves high values and true black.
    samples = np.repeat(np.array([0,0,0,0,12,22,180,180,180,180],dtype=np.uint8),16)
    band = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                   np.broadcast_to(samples[None,:,None], (30,160,3)).copy())
    GL.glUniform2f(loc("u_fov"), 3., .9)
    plain = draw([])[height//2,:,0].astype(int)
    GL.glUniform1f(loc("u_sky_gain"), 4.5)
    boosted = draw([])[height//2,:,0].astype(int)
    assert np.max(boosted-plain)>12
    assert plain.max()>80 and plain.min()==0
    assert np.array_equal(plain[plain>80],boosted[plain>80])
    assert np.array_equal(plain[:40],boosted[:40])
    GL.glUniform1f(loc("u_sky_gain"), 0.)
    GL.glUniform1f(loc("u_sky_brightness"), .17)
    GL.glUniform2f(loc("u_fov"), 1.2, .9)
    GL.glDeleteTextures([band])
    GL.glActiveTexture(GL.GL_TEXTURE0)


def check_surface_projections(loc, draw, width, height):
    # Rotate a tracer map and the camera together, leaving the Sun in space.
    def render(angle, flat, unlit):
        c, s = np.cos(angle), np.sin(angle)
        axes = np.array([[c, s, 0], [-s, c, 0], [0, 0, 1]], np.float32)
        GL.glUniformMatrix3fv(loc("u_surface"), 1, False, axes)
        GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes[[1, 2, 0]])
        GL.glUniform3f(loc("u_eye"), *(axes[0] * 1.45))
        GL.glUniform3f(loc("u_sun_direction"), 1, 0, 0)
        GL.glUniform1i(loc("u_unlit"), unlit)
        GL.glUniform4f(loc("u_map"), 0, 0, np.pi * flat, np.pi/2 * flat)
        return draw([])[:, :, 0].astype(int)

    center = height//2, width//2
    for flat in (False, True):
        daylight = render(0, flat, False)
        midnight = render(np.pi, flat, False)
        assert daylight[center] > 3 * midnight[center], "Lost the terminator at close zoom"
        base = render(0, flat, True)
        assert np.abs(base - render(1.83, flat, True)).mean() < .1, "Surface slipped under camera"
        assert base.std() > 5, "Map lost its surface texture"
        if flat:
            assert base.min() > 100, "Flat projection did not cover the viewport"
            assert daylight[height//2, 1] < midnight[height//2, 1]
            assert np.abs(base[:, 0] - base[:, -1]).mean() < 14, "Longitude seam"
    # With an installed radar texture, the cloud choice must survive a
    # projection switch. The texture should still work when clouds are off.
    GL.glUniform1i(loc("u_venus"), 1)
    clouds = [render(0, flat, True) for flat in (False, True)]
    assert all(image.mean() > 211 for image in clouds)
    assert abs(clouds[0][center] - clouds[1][center]) < 8
    GL.glUniform1i(loc("u_venus"), 0)
    assert render(0, False, True).mean() < 200
    render(0, False, False)


def check_giant_weather(loc, draw, width, height):
    # A synthetic tracer map isolates atmospheric motion from solid rotation.
    GL.glActiveTexture(GL.GL_TEXTURE0)
    y, x = np.mgrid[:360, :720]
    tracer = (172 + 22*np.sin(x*np.pi/10) + 9*np.cos(y*.73)).astype(np.uint8)
    tex = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, np.repeat(tracer[:,:,None], 3, axis=2))
    GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_WRAP_S, GL.GL_REPEAT)
    GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR_MIPMAP_LINEAR)
    GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
    GL.glUniform1i(loc("u_albedo"), 0)
    GL.glUniform1i(loc("u_has_albedo"), 1)
    GL.glUniform1f(loc("u_zoom"), 32.)
    GL.glUniform2f(loc("u_fov"), .32*width/height, .32)

    check_surface_projections(loc, draw, width, height)
    # Isolate weather and seasons from directional lighting.
    GL.glUniform1i(loc("u_unlit"), 1)

    def weather(body, phase=0., idle=0., pole=(0,0,1), sun=1., eye=2.2, vortex=0., cover=.7):
        # Look directly down the indicated pole with exposure fixed.
        back = np.array(pole, np.float32)
        right = np.cross([0,1,0],back)
        right /= np.linalg.norm(right)
        axes = np.array([right, np.cross(back,right), back], np.float32)
        GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
        GL.glUniform3f(loc("u_eye"), *(back*eye))
        GL.glUniform3f(loc("u_sun_direction"), *(back*sun))
        GL.glUniform1i(loc("u_giant"), body)
        GL.glUniform2f(loc("u_solar_clock"), 8771, idle)
        GL.glUniform4fv(loc("u_weather[0]"), 5, np.array([
            0, 0, 120, 1, phase, 0, 0, 0,
            0, 0, 0, 0, cover, vortex, 22, 0, 365, 35, 0, 0], np.float32))
        return draw([])[:,:,:3].astype(int)

    view = (.94, -.042, -.325)
    start = weather(599, pole=view, eye=1.55)
    advanced = weather(599, .63, pole=view, eye=1.55)
    assert np.array_equal(start, weather(599, pole=view, eye=1.55)), "Weather did not rewind"
    assert np.abs(start-advanced).mean() > 3., "Clouds locked to the solid rotation"
    idle = weather(599, idle=8., pole=view, eye=1.55)
    assert 0 < np.abs(start-idle).mean() < .6, "Paused weather must be almost still"
    rollover = weather(599, phase=360., idle=4096., pole=view, eye=1.55)
    assert np.abs(rollover-start).mean() < .05, "Weather jumped at phase rollover"
    for frame in [start, advanced]:
        patch = frame[height//2-12:height//2+12, width//2-12:width//2+12]
        assert np.mean(patch[:,:,0]-patch[:,:,2]) > 25, "Great Red Spot lost its core"

    pole = (.085451, .462400, .882544)
    saturn = weather(699, pole=pole, eye=2.3)
    # The hexagon's apothem and vertex differ by about two degrees.
    assert saturn[height//2,width//2].mean() < 95
    y, x = np.mgrid[:height, :width]
    radius = np.hypot(y-height/2, x-width/2)
    assert saturn[(radius>138)&(radius<150)].mean() > saturn[(radius>68)&(radius<78)].mean()+16
    pole = (-.212,-.967989,.134363)
    summer = weather(799, pole=pole)
    winter = weather(799, pole=pole, sun=-1.)
    assert np.mean(summer[:,:,0]-winter[:,:,0]) > 30, "No summer hood on Uranus"
    view = (.94,.3,.17)
    storm = weather(899, pole=view)
    clear = weather(899, pole=view, vortex=1.)
    assert np.count_nonzero(clear[:,:,0]-storm[:,:,0] > 12) > 400
    GL.glUniform1i(loc("u_has_albedo"), 0)
    check_outer_clouds(weather)
    GL.glUniform1i(loc("u_giant"), 0)
    GL.glUniform1i(loc("u_unlit"), 0)
    GL.glDeleteTextures([tex])


def check_outer_clouds(weather):
    # No tracer map here. The moving detail has to come from the atmosphere.
    saturn = np.array([.085451, .462400, .882544])
    uranus = np.array([-.212, -.967989, .134363])
    neptune = np.array([.355883, -.306810, .882731])
    for body, pole in [(699, -saturn), (799, uranus), (899, -neptune)]:
        def clouds(phase):
            return weather(body, phase=phase, pole=pole, eye=1.83, vortex=1.)
        start = clouds(0.)
        change = np.abs(clouds(.24)-start)
        assert change.mean() > .60, (body, "no moving cloud structure", change.mean())
        assert np.array_equal(start, clouds(0.)), (body, "clouds did not rewind")
        assert np.abs(start-clouds(360.)).mean() < .10, (body, "phase discontinuity")

    # Cassini's southern cyclone has a dark eye surrounded by higher clouds.
    south = weather(699, pole=-saturn, eye=1.38)
    h, w = south.shape[:2]
    y, x = np.mgrid[:h,:w]
    r = np.hypot(y-h/2, x-w/2)
    assert south[r<10].mean()+22 < south[(r>94)&(r<118)].mean()
    # At solar minimum the south polar complex persists while the
    # midlatitude cirrus diminishes. Hold the dark spot out of frame.
    equator = np.array([.871556,.449837,-.195028])
    for latitude in (-36, -69):
        a = np.deg2rad(latitude)
        direction = equator*np.cos(a) + neptune*np.sin(a)
        quiet, active = [weather(899, pole=direction, cover=c, eye=1.34, vortex=1.)
                         for c in (0., 1.)]
        if latitude == -36:
            assert np.max(active-quiet) > 28 and (active-quiet).mean() > 1.
        else:
            assert quiet[h//2,w//2,0] > quiet[:,:,0].mean()+36


def render_atmosphere_phases(loc, draw, body, radius, top, other_day):
    GL.glUniform1i(loc("u_venus"), int(body == 299))
    GL.glUniform1i(loc("u_air_body"), 0)
    GL.glUniform3f(loc("u_sun_direction"), 0, 1, 0)
    reference = draw([])
    GL.glUniform1i(loc("u_air_body"), body)
    GL.glUniform2f(loc("u_air_km"), radius, top)
    frames = []
    for degrees in (0, 90, 165):
        angle = np.radians(degrees)
        GL.glUniform3f(loc("u_sun_direction"), np.cos(angle), np.sin(angle), 0)
        frames.append(draw([]))
    day, quarter, crescent = frames
    # Venus' entire upper haze is subpixel at this scale.
    edge = reference[:, :, 3] < 255
    assert np.any(quarter[edge, :3] > reference[edge, :3].astype(int)+5), ("Missing limb", body)
    assert not day[0, :, :3].any(), ("Unbounded atmosphere", body)
    if other_day is not None:
        GL.glUniform2f(loc("u_solar_clock"), other_day, 0.)
        changed = draw([])
        GL.glUniform2f(loc("u_solar_clock"), 9000., 0.)
        assert np.count_nonzero(changed != crescent) > 100, body
        assert np.array_equal(draw([]), crescent), ("Time reversal", body)
    GL.glUniform1i(loc("u_unlit"), 1)
    unlit = draw([])
    GL.glUniform1i(loc("u_unlit"), 0)
    outside = reference[:, :, 3] == 0
    assert not unlit[outside, :3].any()
    return frames, outside


def check_atmospheres(loc, draw, width, height, output):
    # Camera on +X at 4.3 radii, looking along -X with right along +Y.
    GL.glUniform2f(loc("u_solar_clock"), 9000., 0.)
    profiles = [(399, 6378, 96, None), (499, 3389, 80, 5114.), (299, 6120, 32, 9001.),
                (606, 2575, 600, 5114.), (801, 1353, 36, None), (999, 1188, 235, None)]
    rows = []
    for body, radius, top, other_day in profiles:
        frames, outside = render_atmosphere_phases(loc, draw, body, radius, top, other_day)
        rows.append(np.flipud(np.hstack(frames)))
        if body == 606:
            # High-altitude haze can see over the horizon. Check only rays
            # entirely inside the shadow cylinder on the night side.
            quarter = frames[1]
            right = np.arange(width) + .5 - width/2
            shell = 1 + top/radius
            umbra = outside & (right * (4.3-shell) / (.95*height) < -np.sqrt(shell**2-1))
            assert umbra.any() and not quarter[umbra, :3].any()
            assert np.count_nonzero(outside & (quarter[:, :, 0] > 8) & (right > 0)) > 200
            Image.fromarray(np.flipud(quarter)).save(output / "planetary-haze.png")
        if body == 999:
            crescent = frames[2]
            assert crescent[outside, 2].max() > crescent[outside, 0].max()
    Image.fromarray(np.vstack(rows)).save(output / "atmospheres.png")
    GL.glUniform1i(loc("u_air_body"), 0)
    GL.glUniform3f(loc("u_sun_direction"), 0, 1, 0)


def check_exospheres(loc, draw):
    GL.glUniform2f(loc("u_solar_clock"), 0., 0.)
    GL.glUniform3f(loc("u_sun_direction"), -.6, .8, 0.)
    baseline = draw([]).astype(int)
    outside = baseline[:, :, 3] == 0
    for body, radius in [(199, 3.6), (501, 1.23), (502, 1.16), (503, 1.09), (602, 2.35)]:
        GL.glUniform1i(loc("u_effect"), body)
        GL.glUniform1f(loc("u_extent"), radius)
        enhanced = draw([])
        diff = enhanced.astype(int) - baseline
        assert np.count_nonzero(diff[outside, :3] > 3) > 10, ("Missing emission", body)
        assert not diff[:, :, 3].any(), ("Opaque exosphere", body)
        GL.glUniform1i(loc("u_unlit"), 1)
        assert not draw([])[outside, :3].any(), ("Emission in unlit mode", body)
        GL.glUniform1i(loc("u_unlit"), 0)
        if body == 502:
            GL.glUniform2f(loc("u_solar_clock"), 1., 0.)
            assert (enhanced.astype(int) - draw([])).max() > 6, "Permanent Europa plume"
            GL.glUniform2f(loc("u_solar_clock"), 0., 0.)
    GL.glUniform1i(loc("u_effect"), 0)


def check_mola(loc, draw, width, height):
    # Negative and positive relief should survive the signed texture path.
    GL.glActiveTexture(GL.GL_TEXTURE1)
    heights = np.tile(np.linspace(-7000, 18000, 512, dtype=np.int16), (256, 1))
    tex = texture(GL.GL_R16_SNORM, GL.GL_RED, GL.GL_SHORT, heights)
    GL.glUniform1i(loc("u_mola_base"), 1)
    GL.glUniform1i(loc("u_mola"), 1)
    GL.glUniform1i(loc("u_unlit"), 1)
    GL.glUniform3f(loc("u_relief"), 1., 1., 0.)
    globe = draw([])
    GL.glUniform4f(loc("u_map"), np.pi, 0., 3., 1.4)
    flat = draw([])
    low, high = flat[height//2, width//12], flat[height//2, -width//12]
    assert low[2] > low[0] and high[0] > high[2], (low, high)
    GL.glUniform3f(loc("u_relief"), 1., 1., 1.)
    assert (flat.astype(int) - draw([])).max() > 30, "Missing contour ink"
    GL.glUniform4f(loc("u_map"), 0., 0., 0., 0.)
    GL.glUniform3f(loc("u_relief"), 4., 1., 0.)
    assert np.any(globe[:, :, 3] != draw([])[:, :, 3]), "No terrain displacement"
    GL.glUniform1i(loc("u_unlit"), 0)
    # A small irregular satellite uses its own radius and relief envelope.
    # A broad equatorial ridge must extend the limb without inflating the poles.
    GL.glUniform3f(loc("u_relief"),1.,0.,0.)
    GL.glUniform1f(loc("u_radius_km"),6.2)
    GL.glUniform2f(loc("u_shape_m"),2800.,1.)
    ridge = np.tile((2700*np.cos(np.linspace(-np.pi,np.pi,256))).astype(np.int16)[:,None], (1,512))
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D,0,0,0,512,256,GL.GL_RED,GL.GL_SHORT,ridge)
    moon = draw([])[:,:,3]>128
    assert moon[height//2].sum()>moon[:,width//2].sum()*1.4
    assert moon[height//2,width//2]
    GL.glUniform2f(loc("u_shape_m"),0.,0.)
    GL.glUniform1i(loc("u_mola"), 0)
    GL.glDeleteTextures([tex])
    GL.glActiveTexture(GL.GL_TEXTURE0)


def check_dwarf_surfaces(loc, render, crop, output):
    eris = (2136199, .96, 1.04, .21)
    profiles = [
        eris, (-3, .05, 1.15, .72), (2136472, .77, 1.32, .34), (2136108, .51, 1.01, .46),
        (2090482, .23, 1.02, .62), (2050000, .11, 1.44, .49), (2225088, .14, 1.64, .43),
        (2090377, .32, 1.76, .37),
    ]
    images = [render(v) for v in profiles]
    assert images[0].mean() > 1.8 * images[1].mean()
    assert images[-1][:, :, 0].mean() > 1.6 * images[-1][:, :, 2].mean()
    assert np.array_equal(images[0], render(eris))
    Image.fromarray(np.vstack([np.hstack(row) for row in np.split(np.asarray(images), 2)])).save(
        output / "dwarf-worlds.png")
    GL.glUniform1i(loc("u_unlit"), 1)
    # Bright frost still has detail without directional lighting. The map
    # wraps with the same material at both sides of the antimeridian.
    frost = render(eris)[crop]
    assert frost[:, :, 0].std() > 3 and frost.mean() > 195
    GL.glUniform4f(loc("u_map"), 0, 0, np.pi, np.pi / 2)
    flat = render(eris)
    assert flat.std() > 3
    assert np.abs(flat[:, 0].astype(float) - flat[:, -1]).mean() < 10
    # A downloaded mosaic must take precedence even with a fallback set.
    tex = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                  np.full((8, 16, 3), [74, 37, 12], np.uint8))
    GL.glUniform1i(loc("u_has_albedo"), 1)
    assert np.all(render((999, .52, 1.36, .36)) == [74, 37, 12])
    GL.glDeleteTextures([tex])
    GL.glUniform1i(loc("u_has_albedo"), 0)
    GL.glUniform4f(loc("u_map"), 0, 0, 0, 0)
    GL.glUniform1i(loc("u_unlit"), 0)


def check_chart_dust(loc, draw, width, height, output):
    # Pan the chart right and up, with a ruler of 160 pixels per AU.
    # The entire dust field should translate by exactly the same amount.
    dx,dy = 112,43
    scale = height*.95/160
    GL.glUniform4f(loc("u_dust_chart"),0,0,scale,1)
    centered = draw([])[:,:,:3]
    GL.glUniform4f(loc("u_dust_chart"),-dx/160,-dy/160,scale,1)
    shifted = draw([])[:,:,:3]
    assert centered.max() > 16 and shifted.max() > 16
    error = np.abs(shifted[dy:,dx:].astype(int)-centered[:-dy,:-dx])
    assert error.max() <= 1, error.max()
    # Doubling magnification doubles the distance of features from Sol.
    GL.glUniform4f(loc("u_dust_chart"),0,0,scale/2,1)
    zoom = draw([])[:,:,:3]
    inner = centered[height//4:3*height//4,width//4:3*width//4]
    assert np.abs(zoom[::2,::2].astype(int)-inner).mean() < .3
    GL.glUniform4f(loc("u_dust_chart"),0,0,0,0)
    Image.fromarray(np.hstack((centered,shifted,zoom))[::-1]).save(output/"chart-dust.png")


def check_solar_light(loc, draw, axes, output):
    # Face the equator along +X. Turning the long axis into the image
    # plane should widen the silhouette, while the polar axis stays short.
    front = np.asarray([[0,1,0],[0,0,1],[1,0,0]], np.float32)
    GL.glUniformMatrix3fv(loc("u_axes"),1,False,front)
    GL.glUniform3f(loc("u_eye"),4.3,0,0)
    GL.glUniform3f(loc("u_sun_direction"),1,0,0)
    GL.glUniform3f(loc("u_shape"),1161/798,852/798,513/798)
    GL.glUniform1i(loc("u_world_id"),2136108)
    GL.glUniform4f(loc("u_material"),2136108,.51,1.01,.46)
    short = draw([])
    turn = np.asarray([[0,1,0],[-1,0,0],[0,0,1]], np.float32)
    GL.glUniformMatrix3fv(loc("u_surface"),1,False,turn)
    long = draw([])
    def ratio(frame):
        y,x = np.nonzero(frame[:,:,3] > 128)
        return np.ptp(x)/np.ptp(y)
    assert 1.58 < ratio(short) < 1.74 and 2.15 < ratio(long) < 2.4
    GL.glUniformMatrix3fv(loc("u_surface"),1,False,np.eye(3,dtype=np.float32))
    GL.glUniform3f(loc("u_shape"),1,1,1)
    GL.glUniform4f(loc("u_material"),0,0,0,0)
    GL.glUniform1i(loc("u_world_id"),599)
    GL.glUniform1f(loc("u_radius_km"),70000)
    GL.glUniform3f(loc("u_sun_km"),780000000,0,0)
    GL.glUniform1i(loc("u_casters"),1)
    GL.glUniform4f(loc("u_occulter[0]"),420000,0,0,3650)
    eclipse = draw([])
    GL.glUniform4f(loc("u_occulter[0]"),-420000,0,0,3650)
    clear = draw([])
    h,w = clear.shape[:2]
    assert clear[h//2,w//2,0] > 8*int(eclipse[h//2,w//2,0])
    assert (clear != eclipse).sum() < .01*w*h
    GL.glUniform1i(loc("u_casters"),0)
    GL.glUniform3f(loc("u_sun_direction"),-1,0,0)
    night = draw([])
    GL.glUniform3f(loc("u_pole"),.16,0,.987)
    lights = draw([])
    GL.glUniform1i(loc("u_auroras"),0)
    assert np.array_equal(night,draw([]))
    GL.glUniform1i(loc("u_auroras"),1)
    assert (lights[:,:,2].astype(int)-night[:,:,2]).max() > 40
    GL.glUniform3f(loc("u_pole"),0,0,0)
    GL.glUniform1i(loc("u_background_only"),1)
    GL.glUniform3f(loc("u_solar_eye"),15,0,0)
    distant = draw([])
    GL.glUniform3f(loc("u_solar_eye"),1,0,0)
    dust = draw([])
    assert dust[h//2,w//2,0] > int(distant[h//2,w//2,0])+12
    assert dust[h//2,w//2,0] > int(dust[0,w//2,0])+8
    check_chart_dust(loc,draw,w,h,output)
    Image.fromarray(np.vstack([np.hstack((short,long,eclipse)),np.hstack((night,lights,dust))])[::-1,:,:3]).save(output/"solar-light.png")
    GL.glUniform1i(loc("u_background_only"),0)
    GL.glUniform3f(loc("u_solar_eye"),0,0,0)
    GL.glUniform1i(loc("u_world_id"),0)
    GL.glUniformMatrix3fv(loc("u_axes"),1,False,axes)
    GL.glUniform3fv(loc("u_eye"),1,4.3*axes[2])
    GL.glUniform3f(loc("u_sun_direction"),.811,.324,.487)


def check_ring_profiles(loc, draw, tables, width, height, output):
    axes = np.asarray([[0,1,0],[0,0,1],[1,0,0]], np.float32)
    GL.glUniformMatrix3fv(loc("u_axes"),1,False,axes)
    GL.glUniform3f(loc("u_eye"),4.3,0,0)
    # The ten-metre main sheet is unresolved at equinox. Jupiter's halo
    # and Saturn's extended dust retain their own vertical profiles.
    globe = draw([])
    edge = draw(tables["699"][1:11])
    assert edge[globe[:,:,3]==0].max() <= 2
    Image.fromarray(np.flipud(draw(tables["699"]))).save(output/"edge-on-rings.png")
    GL.glUniform3f(loc("u_eye"),2.422,0,0)
    lip = draw(tables["699"])
    clear = draw([])
    open_sky = (clear[:,:,3]==0)
    assert np.max(lip[:height//4][open_sky[:height//4]])<=2
    assert np.max(abs(lip.astype(int)-clear))>10
    Image.fromarray(np.flipud(lip)).save(output/"ring-lip.png")
    GL.glUniform3f(loc("u_eye"),4.3,0,0)
    GL.glUniform1i(loc("u_world_id"),599)
    GL.glUniform1f(loc("u_radius_km"),69911.)
    clear = draw([])
    halo = draw(tables["599"])
    assert np.count_nonzero((halo[:,:,0]>0)&(clear[:,:,3]==0)) > 50
    assert halo[clear[:,:,3]==0,3].max() < 10
    # Amplifying dust over dark sky must not paint the same light over
    # the bright hemisphere, even looking along the midplane.
    bright = (clear[:,:,3]==255) & (clear[:,:,:3].min(axis=2)>80)
    assert (halo[bright,:3].astype(int)-clear[bright,:3]).max() < 5
    # Test the other tables face on in their ring plane.
    GL.glUniformMatrix3fv(loc("u_axes"),1,False,np.eye(3,dtype=np.float32))
    for body, radius, distance in [(599,69911,6),(799,25362,6),(899,24622,6),(2136108,798,6),(2050000,550,16)]:
        GL.glUniform1i(loc("u_world_id"),body)
        GL.glUniform1f(loc("u_radius_km"),radius)
        GL.glUniform3f(loc("u_eye"),0,0,distance)
        clear = draw([])
        before = draw(tables[str(body)])
        outside = clear[:,:,3]==0
        # Require a visible stretch of ring, not a single bright pixel.
        assert np.count_nonzero(before[outside,0] > 24) > width // 2, body
        if body == 599:
            assert before[outside,3].max() < 2
        if body in (799, 899, 2050000):
            GL.glUniform1f(loc("u_arc_phase"),1.4)
            after = draw(tables[str(body)])
            assert not np.array_equal(before,after), body
            GL.glUniform1f(loc("u_arc_phase"),0.)
            assert np.array_equal(before,draw(tables[str(body)]))
    GL.glUniform1i(loc("u_world_id"),0)
    GL.glUniformMatrix3fv(loc("u_axes"),1,False,axes)
    GL.glUniform3f(loc("u_eye"),4.3,0,0)


def check_world_view(root, width, height, output):
    GL.glActiveTexture(GL.GL_TEXTURE0)
    world = program(root, "world")
    GL.glUseProgram(world)
    loc = lambda name: GL.glGetUniformLocation(world, name)
    angle = np.deg2rad(23)
    s, c = np.sin(angle), np.cos(angle)
    axes = np.asarray([[0, 1, 0], [-s, 0, c], [c, 0, s]], dtype=np.float32)
    GL.glUniformMatrix3fv(loc("u_axes"), 1, False, axes)
    GL.glUniform3f(loc("u_eye"), 4.3 * c, 0, 4.3 * s)
    GL.glUniform2f(loc("u_fov"), width / (1.9 * height), 1 / 1.9)
    GL.glUniform3f(loc("u_color"), .85, .76, .52)
    GL.glUniform3f(loc("u_sun_direction"), .811, .324, .487)
    GL.glUniform1f(loc("u_zoom"), .5)
    def draw(bands):
        GL.glUniform1i(loc("u_band_count"), len(bands))
        if bands:
            GL.glUniform4fv(loc("u_bands[0]"), len(bands), np.asarray(bands, dtype=np.float32))
        GL.glClearColor(0, 0, 0, 1)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, 3)
        return np.frombuffer(GL.glReadPixels(0, 0, width, height,
            GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), dtype=np.uint8).reshape(height, width, 4)
    # Resolve a range of untextured satellites with the same light and camera.
    def material(profile):
        GL.glUniform4f(loc("u_material"), *profile)
        return draw([])[::-1, :, :3]
    dark = material((511,.035,1.24,.82))
    red = material((720,.075,1.63,.79))
    smooth = material((632,.65,1.02,.07))
    nix = material((902,.63,1.,.64))
    assert np.array_equal(dark, material((511,.035,1.24,.82)))
    assert red[:,:,0].mean() > 1.35*red[:,:,2].mean()
    assert nix.mean() > 1.7*dark.mean()
    crop = np.s_[height//2-48:height//2+48, width//2-48:width//2+48]
    def texture_contrast(image):
        return np.abs(np.diff(image[crop].astype(float),axis=1)).mean()/image[crop].mean()
    assert texture_contrast(dark) > 2*texture_contrast(smooth)
    assert np.abs(dark.astype(float)-material((512,.035,1.24,.82))).max() > 20
    Image.fromarray(np.vstack((np.hstack((dark,red)),np.hstack((smooth,nix))))).save(output / "modeled-moons.png")
    check_dwarf_surfaces(loc, material, crop, output)
    check_solar_light(loc, draw, axes, output)
    GL.glUniform4f(loc("u_material"), 0,0,0,0)
    day = draw([]).astype(int)
    GL.glUniform1f(loc("u_timeline_light"), 0.28)
    soft_day = draw([]).astype(int)
    GL.glUniform3f(loc("u_sun_direction"), -.811, -.324, -.487)
    soft_contrast = np.abs(soft_day - draw([])).max()
    GL.glUniform1f(loc("u_timeline_light"), 1.0)
    full_contrast = np.abs(day - draw([])).max()
    assert 0 < soft_contrast < 0.4 * full_contrast, "World scrub contrast should be reduced but visible"
    GL.glUniform3f(loc("u_sun_direction"), .811, .324, .487)
    globe = draw([])
    tables = json.loads((root/"solar/rings.json").read_text())
    test_bands = tables["699"]
    GL.glUniform1i(loc("u_world_id"), 699)
    GL.glUniform1f(loc("u_radius_km"), 58232.)
    ringed = draw(test_bands)
    assert np.array_equal(ringed, draw(test_bands)), "Ring positions flicker at rest"
    exterior = (globe[:, :, 0] == 0) & (ringed[:, :, 0] > 5)
    assert np.count_nonzero(exterior) > 1000, "The renderer did not draw rings beyond the limb"
    assert len(np.unique(ringed[:, :, 0][exterior])) > 35, "Ring bands should vary in apparent density"
    assert np.array_equal(globe[height // 2, width // 2], ringed[height // 2, width // 2]), "Body failed to occlude ring plane"
    Image.fromarray(np.flipud(ringed)).save(output / "ringed-world.png")
    # Subpixel camera offsets should not regenerate the texture or
    # produce large jumps inside the broad rings.
    GL.glUniform4f(loc("u_ray_region"),1,1,.05/width,0)
    moved = draw(test_bands)
    error = np.abs(moved[:,:,0].astype(int)-ringed[:,:,0])
    assert np.percentile(error[exterior],95) <= 6
    GL.glUniform4f(loc("u_ray_region"),1,1,0,0)
    # Render the right half in a smaller viewport. Its rays must match a
    # crop of the full globe rather than squeezing the whole globe into it.
    half = width // 2
    GL.glViewport(0, 0, half, height)
    GL.glUniform4f(loc("u_ray_region"), .5, 1, .5, 0)
    cropped = draw(test_bands)
    difference = np.abs(cropped[:, 2:half - 2].astype(int) - ringed[:, half + 2:width - 2])
    assert np.percentile(difference, 99.9) <= 1, "Clipping changed globe or ring projection"
    GL.glUniform4f(loc("u_ray_region"), 1, 1, 0, 0)
    GL.glViewport(0, 0, width, height)
    check_ring_profiles(loc, draw, tables, width, height, output)
    check_atmospheres(loc, draw, width, height, output)
    check_exospheres(loc, draw)
    check_mola(loc, draw, width, height)
    GL.glUniform1i(loc("u_emissive"), 1)
    GL.glUniform3f(loc("u_eye"), 2.75, 0, 0)
    def solar_frame(seconds):
        GL.glUniform2f(loc("u_solar_clock"), 9200.0, seconds)
        return draw([])

    sun = solar_frame(12.0)
    GL.glUniform2f(loc("u_solar_clock"), 7288., 12.)
    quiet = draw([])
    GL.glUniform2f(loc("u_solar_clock"), 7288.+11*365.25/2, 12.)
    active = draw([])
    Image.fromarray(np.flipud(sun)).save(output / "procedural-sun.png")
    y, x = np.mgrid[:height, :width]
    radius = .95 * height / np.sqrt(2.75**2 - 1.0)
    radial = np.hypot(x + .5 - width / 2, y + .5 - height / 2) / radius
    interior = radial < .70
    corona = (radial > 1.04) & (radial < 1.25)
    assert active[:, :, 1][corona].mean() > quiet[:, :, 1][corona].mean() * 2
    tone = sun[:, :, :3][interior].mean(axis=0)
    assert 0 < tone[0] - tone[2] < 20, ("Expected warm-white Sol", tone)
    assert np.ptp(sun[:, :, 1][interior]) > 75, "Missing photospheric contrast"
    assert sun[:, :, 0][corona].max() > 110, "Missing bright coronal structure beyond the limb"
    # Camera and ephemeris stay fixed. Convection must have local brightening
    # and dimming well inside the disk, including times between flare events.
    for seconds in (0.0, 12.0, 26.0):
        delta = solar_frame(seconds + .5).astype(int) - solar_frame(seconds).astype(int)
        change = delta[:, :, 1][interior]
        assert np.mean(change > 4) > .08 and np.mean(change < -4) > .08, "Frozen solar surface"
        assert np.mean(np.abs(delta[:, :, 0][corona]) > 3) > .01, "Frozen solar atmosphere"
    rollover = np.abs(solar_frame(4095.99).astype(int) - solar_frame(.01).astype(int))
    assert np.percentile(rollover[interior], 95) < 4, "Solar animation jumped at clock rollover"

    GL.glUniform3f(loc("u_eye"), 1.035, 0, 0)
    granulation = solar_frame(12.0)
    gradient = np.diff(granulation[:, :, 1].astype(int), axis=1)
    assert np.abs(gradient).mean() > 2, "Solar approach lost its granular lanes"
    Image.fromarray(np.flipud(granulation)).save(output / "solar-granulation.png")
    # The same shader must show the distant Sun over the shared sky, with a
    # smaller disk at a smaller angular radius and a separately dimmable sky.
    GL.glUniform1i(loc("u_background_only"), 1)
    GL.glUniform1i(loc("u_has_stars"), 1)
    GL.glUniform1i(loc("u_stars"), 0)
    GL.glUniform3f(loc("u_sun_direction"), -1, 0, 0)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    stars = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                    np.full((4, 4, 3), [29, 84, 123], dtype=np.uint8))
    GL.glUniform1f(loc("u_sky_brightness"), 1.0)
    GL.glUniform1f(loc("u_sun_radius"), .065)
    near_sky = draw([])
    GL.glUniform1f(loc("u_sky_brightness"), .17)
    GL.glUniform1f(loc("u_sun_radius"), .018)
    far_sky = draw([])
    near_disk = np.count_nonzero(near_sky[:, :, 0] > 170)
    far_disk = np.count_nonzero(far_sky[:, :, 0] > 170)
    assert near_disk > far_disk * 6 and far_disk > 20
    assert 0 < far_sky[4, 4, 2] < near_sky[4, 4, 2] * .65, (near_sky[4, 4], far_sky[4, 4])
    GL.glUniform1i(loc("u_tinted_star"), 1)
    GL.glUniform1f(loc("u_sun_radius"), .16)
    GL.glUniform3f(loc("u_star_tint"), .15, .35, 1.0)
    blue_star = draw([])
    GL.glUniform3f(loc("u_star_tint"), 1.0, .40, .15)
    red_star = draw([])
    center = (height // 2, width // 2)
    assert int(blue_star[center][2]) - int(blue_star[center][0]) > 25
    assert int(red_star[center][0]) - int(red_star[center][2]) > 25
    assert np.array_equal(blue_star[0], red_star[0])
    Image.fromarray(np.flipud(blue_star)).save(output / "blue-star-photosphere.png")
    check_stellar_surfaces(loc, draw, width, height, output)
    check_galactic_band(loc, draw, width, height)
    check_vega(loc, draw, width, height, output)
    GL.glDeleteTextures([stars])
    GL.glUniform1i(loc("u_background_only"), 0)
    GL.glUniform1i(loc("u_emissive"), 0)
    check_giant_weather(loc, draw, width, height)
    GL.glDeleteProgram(world)


def check_raised_terrain(raster, vao, vertex_count, width, height, height_texture, output, lunar=False):
    GL.glUseProgram(raster)
    GL.glBindVertexArray(vao)
    loc = lambda name: GL.glGetUniformLocation(raster, name)
    tilt = np.deg2rad(77)
    s, c = np.sin(tilt), np.cos(tilt)
    axes = np.array([[0, 1, 0], [s, 0, c], [c, 0, -s]], dtype=np.float32)
    GL.glUniformMatrix3fv(loc("u_view_axes"), 1, False, axes)
    GL.glUniform3f(loc("u_eye"), 1 + .0025 * c, 0, -.0025 * s)
    GL.glUniform2f(loc("u_half_fov"), width / (1.9 * height), 1 / 1.9)
    GL.glUniform1f(loc("u_near"), .00004)
    GL.glUniform1i(loc("u_perspective"), 1)
    GL.glUniform1f(loc("u_body_radius_m"), 1_737_400 if lunar else 6_371_000)
    GL.glUniform1i(loc("u_lunar_relief"), int(lunar))
    GL.glUniform1i(loc("u_signed_elevation"), int(lunar))
    if lunar:
        GL.glUniformMatrix3fv(loc("u_lunar_basis"), 1, False, np.eye(3, dtype=np.float32))
        GL.glUniform3f(loc("u_lunar_sun"), 150e6, 0, 0)
        GL.glUniform3f(loc("u_lunar_earth"), 0, 384400, 0)
    GL.glUniform3f(loc("u_patch"), 0, 0, 1)
    GL.glUniform4f(loc("u_tile"), -.35, .35, .7, 0)
    GL.glUniform4f(loc("u_camera"), 0, 0, 12000, 1)
    GL.glUniform1f(loc("u_zoom"), 100)
    GL.glUniform1f(loc("u_side"), .7)
    GL.glUniform1f(loc("u_contour"), 0)
    GL.glUniform1f(loc("u_earth_lighting"), 0)
    GL.glUniform1i(loc("u_style"), 0)
    GL.glActiveTexture(GL.GL_TEXTURE1)
    v, u = np.mgrid[0:258, 0:258]
    hill = 150.0 + 5000.0 * np.exp(-(((u - 129) / 36) ** 2 + ((v - 125) / 22) ** 2))
    mask = np.ones_like(hill)
    pixels = []
    GL.glEnable(GL.GL_DEPTH_TEST)
    if lunar:
        # Each value is below the reference sphere. Clamping negative heights
        # to zero would make the crater and its surrounding plane coincide.
        forms = [np.full_like(hill, -1350.0), -1350.0 - hill * 0.37]
    else:
        forms = [np.full_like(hill, 150.0), hill]
    for elevations in forms:
        dem = texture(GL.GL_RG32F, GL.GL_RG, GL.GL_FLOAT, np.stack([elevations, mask], axis=-1).astype(np.float32))
        GL.glClearColor(0, 0, 0, 1)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT | GL.GL_DEPTH_BUFFER_BIT)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, vertex_count)
        rasterized = np.frombuffer(GL.glReadPixels(0, 0, width, height,
            GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), dtype=np.uint8).reshape(height, width, 4)
        pixels.append(rasterized)
        GL.glDeleteTextures([dem])
    if not lunar:
        lake = np.zeros((258, 258, 2), dtype=np.uint8)
        lake[..., 1] = 255
        dem = texture(GL.GL_RG32F, GL.GL_RG, GL.GL_FLOAT,
                      np.stack([hill, mask], axis=-1).astype(np.float32))
        GL.glUniform1i(loc("u_show_water"), 1)
        GL.glUniform1f(loc("u_contour"), 100)
        GL.glActiveTexture(GL.GL_TEXTURE2)
        color_masks = []
        for hole in (False, True):
            if hole:
                lake[(u-129)**2 + (v-125)**2 < 30**2, 1] = 0
            water = texture(GL.GL_RG8, GL.GL_RG, GL.GL_UNSIGNED_BYTE, lake)
            GL.glClear(GL.GL_COLOR_BUFFER_BIT | GL.GL_DEPTH_BUFFER_BIT)
            GL.glDrawArrays(GL.GL_TRIANGLES, 0, vertex_count)
            image = np.frombuffer(GL.glReadPixels(0, 0, width, height,
                GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), dtype=np.uint8).reshape(height, width, 4)
            color_masks.append(image[..., 2] > 130)
            GL.glDeleteTextures([water])
        assert np.count_nonzero(color_masks[0]) > 3000, "Relief punched holes in a lake"
        assert np.count_nonzero(color_masks[0] & ~color_masks[1]) > 250, "Lake covered its island"
        Image.fromarray(np.flipud(image)).save(output / "tilted-lake.png")
        GL.glUniform1f(loc("u_contour"), 0)
        GL.glUniform1i(loc("u_show_water"), 0)
        GL.glActiveTexture(GL.GL_TEXTURE1)
        GL.glDeleteTextures([dem])
    GL.glDisable(GL.GL_DEPTH_TEST)
    flat, raised = pixels
    visible = lambda image: image[:, :, :3].max(axis=2) > 50
    silhouette = visible(flat) ^ visible(raised)
    Image.fromarray(np.flipud(raised)).save(output / ("tilted-lunar-crater.png" if lunar else "tilted-terrain.png"))
    assert np.count_nonzero(silhouette) > 300, "Elevation should change the perspective silhouette"
    GL.glBindTexture(GL.GL_TEXTURE_2D, height_texture)
    GL.glUniform1i(loc("u_perspective"), 0)
    GL.glUniform1i(loc("u_lunar_relief"), 0)
    GL.glUniform1i(loc("u_signed_elevation"), 0)


def check_draped_vectors(root, raster, terrain_vao, vertex_count, width, height, height_texture, output):
    draped = program(root, "terrain_vector")
    side = 180.0 / 256.0
    center = side * 0.5
    lat = lon = np.deg2rad(center)
    normal = np.array([np.cos(lat) * np.cos(lon), np.cos(lat) * np.sin(lon), np.sin(lat)])
    east = np.array([-np.sin(lon), np.cos(lon), 0])
    north = np.cross(normal, east)
    tilt = np.deg2rad(77)
    s, c = np.sin(tilt), np.cos(tilt)
    axes = np.array([east, north * c + normal * s, normal * c - north * s], dtype=np.float32)
    eye = normal + axes[2] * .0025

    def apply_pose(shader):
        loc = lambda name: GL.glGetUniformLocation(shader, name)
        GL.glUseProgram(shader)
        GL.glUniformMatrix3fv(loc("u_view_axes"), 1, False, axes)
        GL.glUniform3f(loc("u_eye"), *eye)
        GL.glUniform2f(loc("u_view"), width, height)
        GL.glUniform2f(loc("u_half_fov"), width / (1.9 * height), 1 / 1.9)
        GL.glUniform1f(loc("u_near"), .00004)
        GL.glUniform1i(loc("u_perspective"), 1)
        GL.glUniform1f(loc("u_body_radius_m"), 6_371_000)
        GL.glUniform4f(loc("u_camera"), center, center, 12000, 1)
        return loc

    v, u = np.mgrid[0:258, 0:258]
    meters = 180.0 + 2600.0 * np.exp(-(((u - 128.5) / 25) ** 2 + ((v - 128.5) / 25) ** 2))
    dem_data = np.stack([meters, np.ones_like(meters)], axis=-1).astype(np.float32)
    GL.glActiveTexture(GL.GL_TEXTURE1)
    dem = texture(GL.GL_RG32F, GL.GL_RG, GL.GL_FLOAT, dem_data)
    GL.glActiveTexture(GL.GL_TEXTURE6)
    dem_atlas = GL.glGenTextures(1)
    GL.glBindTexture(GL.GL_TEXTURE_2D_ARRAY, dem_atlas)
    GL.glTexImage3D(GL.GL_TEXTURE_2D_ARRAY, 0, GL.GL_RG32F, 258, 258, 1, 0, GL.GL_RG, GL.GL_FLOAT, dem_data)
    for setting in [GL.GL_TEXTURE_MIN_FILTER, GL.GL_TEXTURE_MAG_FILTER]:
        GL.glTexParameteri(GL.GL_TEXTURE_2D_ARRAY, setting, GL.GL_LINEAR)
    GL.glActiveTexture(GL.GL_TEXTURE7)
    key = ((8 << 24) | (127 << 12) | 256) + 1
    pages = np.zeros((1, 512, 4), dtype=np.uint32)
    # Match terrain_vector.geom's page-table lookup.
    hashed = (key * 2654435761) & 0xffffffff
    pages[0, (hashed ^ (hashed >> 16)) & (pages.shape[1]-1)] = [key, 1, 8, 32]
    page_table = texture(GL.GL_RGBA32UI, GL.GL_RGBA_INTEGER, GL.GL_UNSIGNED_INT, pages)
    for setting in [GL.GL_TEXTURE_MIN_FILTER, GL.GL_TEXTURE_MAG_FILTER]:
        GL.glTexParameteri(GL.GL_TEXTURE_2D, setting, GL.GL_NEAREST)

    loc = apply_pose(raster)
    GL.glUniform3f(loc("u_patch"), 0, 0, 1)
    GL.glUniform4f(loc("u_tile"), -center, side, side, 0)
    GL.glUniform1f(loc("u_side"), side)
    GL.glClear(GL.GL_COLOR_BUFFER_BIT | GL.GL_DEPTH_BUFFER_BIT)
    GL.glEnable(GL.GL_DEPTH_TEST)
    GL.glBindVertexArray(terrain_vao)
    GL.glDrawArrays(GL.GL_TRIANGLES, 0, vertex_count)
    GL.glDepthMask(GL.GL_FALSE)

    vao, buffer = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
    GL.glBindVertexArray(vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, buffer)
    for index, size, offset in [(0, 4, 0), (1, 2, 16)]:
        GL.glEnableVertexAttribArray(index)
        GL.glVertexAttribPointer(index, size, GL.GL_FLOAT, False, 24, ctypes.c_void_p(offset))
        GL.glVertexAttribDivisor(index, 1)

    loc = apply_pose(draped)
    GL.glUniform1i(loc("u_terrain_dem"), 6)
    GL.glUniform1i(loc("u_terrain_pages"), 7)
    GL.glUniform1i(loc("u_dem_level"), 8)
    GL.glUniform1f(loc("u_drape_step"), side / 32.0)
    GL.glUniform1f(loc("u_drape_relief"), meters.max() / 6371000.0)
    GL.glUniform1f(loc("u_width"), 3)
    GL.glUniform4f(loc("u_color"), 1, 0, 0, 1)

    def line(record):
        data = np.array(record, dtype=np.float32)
        GL.glBufferData(GL.GL_ARRAY_BUFFER, data.nbytes, data, GL.GL_STATIC_DRAW)
        GL.glDrawArraysInstanced(GL.GL_POINTS, 0, 4, 1)
        return np.frombuffer(GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE),
            dtype=np.uint8).reshape(height, width, 4)

    hidden = line([center - .018, .54, center + .018, .54, 0, 0])
    assert not np.any(hidden[:, :, 0] > 240), "The ridge must hide a line on its far side"
    image = line([.10, center, side - .10, center, 0, 0])
    crest = normal * (1 + 2780.0 / 6371000.0)
    offset = axes @ (crest - eye)
    crest_y = height / 2 + height * .95 * offset[1] / -offset[2]
    Image.fromarray(np.flipud(image)).save(output / "draped-vector.png")
    assert np.any(image[int(crest_y)-3:int(crest_y)+4, width//2-8:width//2+9, 0] > 240), (
        "The line must rise with the mesh between its low endpoints", crest_y
    )

    assert np.count_nonzero((image[:, 20:-20, 0] > 190).any(axis=0)) > width - 46, (
        "The draped line must stay continuous across the rise and descent"
    )

    GL.glDepthMask(GL.GL_TRUE)
    GL.glDisable(GL.GL_DEPTH_TEST)
    GL.glDeleteBuffers(1, [buffer])
    GL.glDeleteVertexArrays(1, [vao])
    GL.glDeleteTextures([dem, dem_atlas, page_table])
    GL.glDeleteProgram(draped)
    GL.glActiveTexture(GL.GL_TEXTURE1)
    GL.glBindTexture(GL.GL_TEXTURE_2D, height_texture)
    GL.glUseProgram(raster)
    GL.glUniform1i(GL.glGetUniformLocation(raster, "u_perspective"), 0)


def check_vectors(vectors, width, height, output):
    vector_vao, vector_buffer = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
    GL.glBindVertexArray(vector_vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, vector_buffer)
    for index, size, offset in [(0, 4, 0), (1, 2, 16)]:
        GL.glEnableVertexAttribArray(index)
        GL.glVertexAttribPointer(index, size, GL.GL_FLOAT, False, 24, ctypes.c_void_p(offset))
        GL.glVertexAttribDivisor(index, 1)
    GL.glUseProgram(vectors)
    vu = lambda name: GL.glGetUniformLocation(vectors, name)
    GL.glUniform4f(vu("u_camera"), 0, 0, 300, 0)
    GL.glUniform2f(vu("u_view"), width, height)
    GL.glUniform1f(vu("u_blend"), 0)
    GL.glUniform4f(vu("u_color"), 1, 0, 0, 1)
    GL.glUniform1i(vu("u_dashed"), 0)
    GL.glUniform1f(vu("u_shift"), 0)
    for name, instance, stroke, count in [
        ("vector-line", [-5, 0, 5, 0, 1, 0], 4, 6),
        ("vector-triangle", [-5, -5, 5, -5, 0, 5], 0, 3)]:
        data = np.array(instance, dtype=np.float32)
        GL.glBufferData(GL.GL_ARRAY_BUFFER, data.nbytes, data, GL.GL_STATIC_DRAW)
        GL.glUniform1f(vu("u_width"), stroke)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT)
        GL.glDrawArraysInstanced(GL.GL_TRIANGLES, 0, count, 1)
        pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        image = np.frombuffer(pixels, dtype=np.uint8).reshape(height, width, 4)
        red = (image[:, :, 0] > 240) & (image[:, :, 1] < 20)
        assert np.count_nonzero(red) > 100, f"Vector instance failed: {name}"
        Image.fromarray(np.flipud(image)).save(output / f"{name}.png")
        if name == "vector-line":
            GL.glUniform1f(vu("u_earth_lighting"), 1)
            for dimming in [.60, .78]:  # Country boundaries and coastlines.
                GL.glUniform1f(vu("u_night_dimming"), dimming)
                for sun_x, expected in [(-1.0, 1.0 - dimming), (1.0, 1.0)]:
                    GL.glUniform3f(vu("u_sun"), sun_x, 0, 0)
                    GL.glClear(GL.GL_COLOR_BUFFER_BIT)
                    GL.glDrawArraysInstanced(GL.GL_TRIANGLES, 0, count, 1)
                    border = np.frombuffer(GL.glReadPixels(0, 0, width, height, GL.GL_RGBA,
                        GL.GL_UNSIGNED_BYTE), dtype=np.uint8).reshape(height, width, 4)
                    assert abs(int(border[:, :, 0].max()) - expected * int(image[:, :, 0].max())) <= 1
            GL.glUniform1f(vu("u_night_dimming"), 0)
    GL.glDeleteBuffers(1, [vector_buffer])
    GL.glDeleteVertexArrays(1, [vector_vao])


def check_constellation_projection(root, width, height):
    figures = program(root, "figures")
    vao, vbo = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
    GL.glBindVertexArray(vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, vbo)
    directions = np.array([[-.28, -.16, -1], [.35, .21, -1],
        [-.28, .16, 1], [.35, -.21, 1]], dtype=np.float32)
    GL.glBufferData(GL.GL_ARRAY_BUFFER, directions.nbytes, directions, GL.GL_STATIC_DRAW)
    GL.glEnableVertexAttribArray(0)
    GL.glVertexAttribPointer(0, 3, GL.GL_FLOAT, False, 12, ctypes.c_void_p(0))
    GL.glUseProgram(figures)
    uniform = lambda name: GL.glGetUniformLocation(figures, name)
    focal = .95 * min(width, height)
    GL.glUniform2f(uniform("u_fov"), width / (2 * focal), height / (2 * focal))
    GL.glUniform1f(uniform("u_opacity"), 1)
    GL.glClearColor(0, 0, 0, 1)
    for theta in [0, .37]:
        s, c = np.sin(theta), np.cos(theta)
        axes = np.array([[c, s, 0], [-s, c, 0], [0, 0, 1]], dtype=np.float32)
        GL.glUniformMatrix3fv(uniform("u_camera_inertial"), 1, False, axes)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT)
        GL.glDrawArrays(GL.GL_LINES, 0, len(directions))
        pixels = np.frombuffer(GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE),
            dtype=np.uint8).reshape(height, width, 4)
        camera = directions[:2] @ axes.T
        x, y = (camera[:, :2] * focal + [width / 2, height / 2]).T
        for px, py in zip(x, y):
            assert pixels[round(py)-2:round(py)+3, round(px)-2:round(px)+3, 2].max() > 100
        drawn_y, drawn_x = np.where(pixels[:, :, 2] > 0)
        deviation = abs((drawn_x + .5 - x[0]) * (y[1] - y[0]) - (drawn_y + .5 - y[0]) * (x[1] - x[0]))
        assert len(drawn_x) > 100 and deviation.max() < np.hypot(x[1] - x[0], y[1] - y[0])
    GL.glDeleteBuffers(1, [vbo])
    GL.glDeleteVertexArrays(1, [vao])
    GL.glDeleteProgram(figures)


def check_natural_terrain_tone(raster, draw, width, height, textures):
    uniform = lambda name: GL.glGetUniformLocation(raster, name)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    color = np.full((258, 258, 4), [181, 160, 124, 255], np.uint8)
    color[:129, :, :3] = [119, 152, 105]
    base = texture(GL.GL_RGBA8, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, color)
    GL.glActiveTexture(GL.GL_TEXTURE1)
    dem = np.empty((258, 258, 2), dtype=np.float32)
    dem[:] = [320, 0]
    heights = texture(GL.GL_RG32F, GL.GL_RG, GL.GL_FLOAT, dem)
    GL.glUniform1f(uniform("u_side"), .25)

    def frame(zoom, interval=0, rgb=False, scale_zoom=None):
        draw(lon=45, blend=0, zoom=zoom, interval=interval, scale_zoom=scale_zoom)
        pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        color_pixels = np.frombuffer(pixels, np.uint8).reshape(height, width, 4)[:, :, :3]
        return color_pixels if rgb else color_pixels @ [.299, .587, .114]

    no_dem = frame(12.0)
    for height_m in [320.0, 610.0]:
        # Simulate arrival of a different terrain level at a static camera.
        dem[:] = [height_m, 1.0]
        GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RG, GL.GL_FLOAT, dem)
        for zoom in [4.0, 6.0, 7.5, 9.0, 14.0, 28.0]:
            measured = frame(zoom)
            for row in [height // 4, 3 * height // 4]:
                assert abs(measured[row, width // 2] - no_dem[row, width // 2]) <= 1, (height_m, zoom, row)

    # A steep ridge with enough sub-pixel contours to look gray if every line
    # is drawn at full opacity. Index contours must still be visible.
    dem[:, :, 0] = 8000 + 1300 * np.abs(np.arange(258) - 64)
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RG, GL.GL_FLOAT, dem)
    relief = frame(12.0)
    assert np.mean(np.abs(relief - no_dem)) > 10.0, "Terrain relief disappeared"
    coarse = frame(12.0, 100)
    fine = frame(12.0, 50)
    full_field_dim = np.mean(relief - fine)
    step_dim = np.mean(coarse - fine)
    assert full_field_dim < 8.0 and abs(step_dim) < 3.0, (full_field_dim, step_dim)
    assert np.max(relief - fine) > 10.0, "Index contours disappeared"

    # Drive a gradual change from green through yellow-green into brown at
    # constant elevation. The derived palette should add intermediate colors.
    dem[:] = [320, 1]
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RG, GL.GL_FLOAT, dem)
    color[:, :, :3] = [143, 143, 106]
    color[:, :, 0] = np.clip(143 + 3 * (np.arange(258) - 64), 30, 240)
    GL.glActiveTexture(GL.GL_TEXTURE0)
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, color)
    row = frame(12.0, rgb=True)[height // 2].astype(int)
    assert len(np.unique(row, axis=0)) > 30
    assert np.abs(np.diff(row, axis=0)).max() <= 2, "Hard palette boundary in a continuous source"

    # Keep a common footprint to isolate the style from the change in camera scale.
    color[:, :, :3] = [173, 145, 109]
    color[:129, :, :3] = [118, 149, 99]
    tint = np.clip((np.arange(258) - 64) * 4, -38, 38)
    color[:, :, :3] = color[:, :, :3] + tint[None, :, None]
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, color)
    mid, close = [frame(zoom, rgb=True, scale_zoom=16.0).astype(int) for zoom in (28.0, 128.0)]
    for row in (height // 4, height * 3 // 4):
        mid_span = np.ptp(mid[row] @ [.299, .587, .114])
        close_span = np.ptp(close[row] @ [.299, .587, .114])
        assert mid_span > 15 and close_span < .65 * mid_span, (mid_span, close_span)
    assert close[height * 3 // 4, width // 2, 1] > close[height * 3 // 4, width // 2, 0]
    assert close[height // 4, width // 2, 0] > close[height // 4, width // 2, 1]

    GL.glActiveTexture(GL.GL_TEXTURE1)
    dem[:, :, 0] = 340 + 18 * np.abs(np.arange(258) - 64)
    GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, GL.GL_RG, GL.GL_FLOAT, dem)
    mid_relief = frame(28.0, scale_zoom=16.0) - (mid @ [.299, .587, .114])
    close_relief = frame(128.0, scale_zoom=16.0) - (close @ [.299, .587, .114])
    assert np.mean(np.abs(close_relief)) > 1.45 * np.mean(np.abs(mid_relief))

    for unit in (0, 1):
        GL.glActiveTexture(GL.GL_TEXTURE0 + unit)
        GL.glBindTexture(GL.GL_TEXTURE_2D, textures[unit])
    GL.glDeleteTextures([base, heights])
    GL.glUniform1f(uniform("u_side"), 180)


def warm_frame_timings(draw):
    # Measure warm GPU drawing with all source textures resident. Readback is
    # used only above for assertions and is excluded from these timings.
    timings = []
    for i in range(70):
        start = time.perf_counter()
        draw(1, 35, -105 + i * 0.01, 0, 6)
        GL.glFinish()
        if i >= 10:
            timings.append((time.perf_counter() - start) * 1000)
    return timings


def check_real_nucleus(root, width, height, obj, output):
    vertices, faces = [], []
    for line in obj.read_text().splitlines():
        if line.startswith("v "):
            vertices.append(tuple(map(float, line.split()[1:4])))
        elif line.startswith("f "):
            faces.append(tuple(int(corner.split("/")[0]) - 1 for corner in line.split()[1:]))
    pos = np.asarray(vertices, dtype=np.float32)[faces]
    normal = np.cross(pos[:, 1] - pos[:, 0], pos[:, 2] - pos[:, 0])
    length = np.linalg.norm(normal, axis=1)
    pos, normal = pos[length > 1e-12], normal[length > 1e-12] / length[length > 1e-12, None]
    data = np.concatenate((pos, np.repeat(normal[:, None, :], 3, axis=1)), axis=2)
    mesh = program(root / "gpu", "nucleus")
    GL.glUseProgram(mesh)
    vao, buf = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
    GL.glBindVertexArray(vao)
    GL.glBindBuffer(GL.GL_ARRAY_BUFFER, buf)
    GL.glBufferData(GL.GL_ARRAY_BUFFER, data.nbytes, data, GL.GL_STATIC_DRAW)
    for slot in range(2):
        GL.glEnableVertexAttribArray(slot)
        GL.glVertexAttribPointer(slot, 3, GL.GL_FLOAT, False, 24, ctypes.c_void_p(12 * slot))
    loc = lambda name: GL.glGetUniformLocation(mesh, name)
    for uniform in ("u_axes", "u_body_basis"):
        GL.glUniformMatrix3fv(loc(uniform), 1, False, np.eye(3, dtype=np.float32))
    GL.glUniform2f(loc("u_scale"), .3 * height / width, .3)
    GL.glUniform3f(loc("u_sun"), -.4, .25, 1.0)
    GL.glEnable(GL.GL_DEPTH_TEST)
    GL.glDisable(GL.GL_BLEND)
    GL.glClearColor(.015, .023, .040, 1.0)
    images = []
    for spin in (0.1, 0.8):
        GL.glUniform1f(loc("u_spin"), spin)
        GL.glClear(GL.GL_COLOR_BUFFER_BIT | GL.GL_DEPTH_BUFFER_BIT)
        GL.glDrawArrays(GL.GL_TRIANGLES, 0, len(data) * 3)
        pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
        images.append(np.frombuffer(pixels, dtype=np.uint8).reshape(height, width, 4))
    near = images[0][:, :, 0]
    assert np.count_nonzero(near > 70) > 400 and np.count_nonzero(near > 110) > 100
    assert np.count_nonzero(images[0] != images[1]) > width * height * .10
    Image.fromarray(np.flipud(images[0])).save(output / "67p-nucleus.png")
    GL.glDisable(GL.GL_DEPTH_TEST)
    GL.glDeleteBuffers(1, [buf])
    GL.glDeleteVertexArrays(1, [vao])
    GL.glDeleteProgram(mesh)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=Path("/tmp/geography-gpu-acceptance"))
    parser.add_argument("--solar-only", action="store_true")
    parser.add_argument("--nucleus-obj", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    root = Path(__file__).resolve().parents[1] / "crates/clip-file-manager/src/file_manager/geography"
    width, height = 512, 384
    display, surface, ctx = context(width, height)
    try:
        if args.solar_only:
            GL.glViewport(0, 0, width, height)
            vao = GL.glGenVertexArrays(1)
            GL.glBindVertexArray(vao)
            check_sky_sizes(root, width, height)
            check_world_view(root, width, height, args.output)
            check_constellation_projection(root, width, height)
            check_catalog_stars(root, width, height)
            GL.glBindVertexArray(vao)
            check_stellar_systems(root, width, height, args.output)
            check_turtles(root, width, height, args.output)
            if args.nucleus_obj:
                check_real_nucleus(root, width, height, args.nucleus_obj, args.output)
            GL.glDeleteVertexArrays(1, [vao])
            assert GL.glGetError() == GL.GL_NO_ERROR
            print("Solar shaders, giant weather, stars, galaxy profiles, gas and cosmic web passed")
            return
        raster, vectors = program(root, "map"), program(root, "vector")
        renderer = GL.glGetString(GL.GL_RENDERER).decode()
        grid = np.array([((x + dx) / 32, (y + dy) / 32) for y in range(32) for x in range(32)
            for dx, dy in [(0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)]], dtype=np.float32)
        vao, buffer = GL.glGenVertexArrays(1), GL.glGenBuffers(1)
        GL.glBindVertexArray(vao)
        GL.glBindBuffer(GL.GL_ARRAY_BUFFER, buffer)
        GL.glBufferData(GL.GL_ARRAY_BUFFER, grid.nbytes, grid, GL.GL_STATIC_DRAW)
        GL.glEnableVertexAttribArray(0)
        GL.glVertexAttribPointer(0, 2, GL.GL_FLOAT, False, 8, ctypes.c_void_p(0))
        y, x = np.mgrid[0:258, 0:258]
        color = np.stack([70 + x // 3, 90 + y // 3, np.full_like(x, 80), np.full_like(x, 255)], axis=-1).astype(np.uint8)
        elevation = np.stack([500 + x * 5 + y * 3, np.ones_like(x)], axis=-1).astype(np.float32)
        water = np.zeros((258, 258), dtype=np.uint8)
        textures = [texture(GL.GL_RGBA8, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, color),
            texture(GL.GL_RG32F, GL.GL_RG, GL.GL_FLOAT, elevation),
            texture(GL.GL_R8, GL.GL_RED, GL.GL_UNSIGNED_BYTE, water)]
        GL.glViewport(0, 0, width, height)
        GL.glUseProgram(raster)
        uniform = lambda name: GL.glGetUniformLocation(raster, name)
        for unit, name in enumerate(["u_color", "u_height", "u_water"]):
            GL.glActiveTexture(GL.GL_TEXTURE0 + unit)
            GL.glBindTexture(GL.GL_TEXTURE_2D, textures[unit])
            GL.glUniform1i(uniform(name), unit)
        GL.glUniform2f(uniform("u_view"), width, height)
        GL.glUniform1i(uniform("u_show_water"), 1)
        GL.glUniform1f(uniform("u_side"), 180)

        def draw(style=0, lat=0, lon=0, blend=1, zoom=1, interval=None, scale_zoom=None):
            GL.glUseProgram(raster)
            GL.glBindVertexArray(vao)
            GL.glClearColor(0.02, 0.03, 0.04, 1)
            GL.glClear(GL.GL_COLOR_BUFFER_BIT)
            GL.glUniform4f(uniform("u_camera"), lat, lon, min(width, height) * 0.43 * (zoom if scale_zoom is None else scale_zoom), blend)
            GL.glUniform1f(uniform("u_blend"), blend)
            GL.glUniform1f(uniform("u_zoom"), zoom)
            GL.glUniform1f(uniform("u_longitude"), lon)
            GL.glUniform1i(uniform("u_style"), style)
            GL.glUniform1f(uniform("u_contour"), (100 if zoom >= 3.5 else 0) if interval is None else interval)
            for west in [-180, 0]:
                relative = (west + 90 - lon + 180) % 360 - 180 - 90
                for shift in [-360, 0, 360]:
                    if relative + shift > 180 or relative + shift + 180 < -180:
                        continue
                    GL.glUniform4f(uniform("u_tile"), relative + shift, 90, 180, 0)
                    GL.glDrawArrays(GL.GL_TRIANGLES, 0, len(grid))

        images = []
        for name, style, lat, lon, blend, zoom in [
            ("natural-globe", 0, 0, 0, 1, 1), ("panned-globe", 0, 35, -105, 1, 1),
            ("transition", 0, 35, -105, 0.5, 3.15), ("flat-contours", 1, 35, -105, 0, 6),
            ("natural-detail", 0, 35, -105, 0, 12),
            ("oilslick", 2, 35, -105, 0, 6), ("hillshade", 3, 35, -105, 0, 6)]:
            draw(style, lat, lon, blend, zoom)
            pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
            image = Image.frombytes("RGBA", (width, height), pixels).transpose(Image.Transpose.FLIP_TOP_BOTTOM)
            image.save(args.output / f"{name}.png")
            assert len(np.unique(np.asarray(image.convert("RGB")).reshape(-1, 3), axis=0)) > 10, f"Empty or constant map: {name}"
            images.append(pixels)
        assert len(set(images)) == len(images), "Camera/style changes did not affect rendering"
        check_natural_terrain_tone(raster, draw, width, height, textures)

        # Flat water at zero elevation is common in coastal DEMs. Use a
        # diagonal bank to check that the transitions interpolate off-grid.
        coastal = color.copy()
        coastal[:, :, :3] = [120, 160, 95]
        slope = x + y > 258
        shoreline = np.stack([350.0 * slope, np.ones_like(x)], axis=-1).astype(np.float32)
        river_bank = np.where(slope, 128, 255).astype(np.uint8)
        gl_inputs = [(GL.GL_RGBA, GL.GL_UNSIGNED_BYTE), (GL.GL_RG, GL.GL_FLOAT), (GL.GL_RED, GL.GL_UNSIGNED_BYTE)]
        for label, height_data, mask_data in [
            ("coastal-edge", shoreline, water), ("river-mask-edge", elevation, river_bank)
        ]:
            for unit, data in enumerate([coastal, height_data, mask_data]):
                GL.glActiveTexture(GL.GL_TEXTURE0 + unit)
                GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, *gl_inputs[unit], data)
            draw(lat=0, lon=90, blend=0, zoom=30)
            pixels = GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE)
            image = np.frombuffer(pixels, dtype=np.uint8).reshape(height, width, 4)
            assert np.count_nonzero((image[:, :, 1] > image[:, :, 2]) & (image[:, :, 2] > 85)) > 100
            blended = (image[:, :, 1] > 85) & (abs(image[:, :, 1].astype(int) - image[:, :, 2]) < 12)
            assert np.count_nonzero(blended) > 30, label
            Image.fromarray(np.flipud(image)).save(args.output / f"{label}.png")
        for unit, data in enumerate([color, elevation, water]):
            GL.glActiveTexture(GL.GL_TEXTURE0 + unit)
            GL.glTexSubImage2D(GL.GL_TEXTURE_2D, 0, 0, 0, 258, 258, *gl_inputs[unit], data)

        # A white center, a dimmer suburb, and the JPEG's blue background.
        GL.glActiveTexture(GL.GL_TEXTURE5)
        longitude = np.abs((np.arange(720) + 0.5) / 2 - 180)
        night_source = np.tile([49, 49, 79], (360, 720, 1)).astype(np.uint8)
        night_source[:, longitude < 2.5] = [102, 102, 102]
        night_source[:, longitude < 1] = [255, 255, 255]
        night_texture = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE, night_source)
        GL.glTexParameteri(GL.GL_TEXTURE_2D, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR_MIPMAP_LINEAR)
        GL.glGenerateMipmap(GL.GL_TEXTURE_2D)
        GL.glUniform1i(uniform("u_night"), 5)

        def lit_exposure(sun_x, lights, blend=0, zoom=3, exposure=1.0):
            GL.glUniform3f(uniform("u_sun"), sun_x, 0, 0)
            GL.glUniform1i(uniform("u_black_marble"), lights)
            GL.glUniform1f(uniform("u_earth_lighting"), exposure)
            draw(blend=blend, zoom=zoom)
            return np.frombuffer(GL.glReadPixels(0, height // 2, width, 1, GL.GL_RGBA,
                GL.GL_UNSIGNED_BYTE), dtype=np.uint8).reshape(width, 4)[:, :3].astype(int)

        # Toggle polar emission independently of the night shading.
        GL.glUniform3f(uniform("u_sun"),0,0,-150e6)
        GL.glUniform1f(uniform("u_earth_lighting"),1.)
        for projection in (0, 1):
            polar = []
            for enabled in (1,0,1):
                GL.glUniform1i(uniform("u_auroras"),enabled)
                draw(lat=70,lon=-72,blend=projection,zoom=1)
                pixels = GL.glReadPixels(0,0,width,height,GL.GL_RGBA,GL.GL_UNSIGNED_BYTE)
                polar.append(np.frombuffer(pixels,dtype=np.uint8).reshape(height,width,4))
            assert np.array_equal(polar[0],polar[2])
            assert (polar[0][:,:,1].astype(int)-polar[1][:,:,1]).max()>20
        unlit = lit_exposure(-150e6, 0)
        lit = lit_exposure(-150e6, 1)
        center = width // 2
        core, outskirts = lit[center], lit[center + 16]
        assert min(core) > 220 and max(core) - min(core) < 32, core
        warm_shift = outskirts - unlit[center + 16]
        assert warm_shift[0] > warm_shift[1] > warm_shift[2], warm_shift
        assert 12 < outskirts[0] - unlit[center + 16, 0] < 95
        assert 0 < lit[center + 23, 0] - unlit[center + 23, 0] < 12
        assert np.array_equal(lit[center + 40], unlit[center + 40])
        assert np.array_equal(lit_exposure(150e6, 0), lit_exposure(150e6, 1))
        day_palette = lit_exposure(-150e6, 1, exposure=0.0)
        assert np.array_equal(day_palette, lit_exposure(150e6, 1, exposure=0.0))
        half = lit_exposure(-150e6, 1, exposure=0.5)
        assert np.all(np.abs(half - (lit + day_palette) / 2) <= 1)
        assert np.all(lit_exposure(-150e6, 0, 1, 1)[center] < unlit[center])
        assert np.array_equal(lit_exposure(-150e6, 0, 1, 4)[center],
            lit_exposure(-150e6, 0, 0, 4)[center])
        faded = lit_exposure(-150e6, 1, zoom=6) - lit_exposure(-150e6, 0, zoom=6)
        assert 0 < faded[center, 0] < .5 * (lit[center, 0] - unlit[center, 0])
        assert np.array_equal(lit_exposure(-150e6, 1, zoom=10), lit_exposure(-150e6, 0, zoom=10))

        day = lit_exposure(150e6, 1)
        GL.glUniform1f(uniform("u_timeline_light"), 0.28)
        soft_night = lit_exposure(-150e6, 1)
        soft_day = lit_exposure(150e6, 1)
        assert not np.array_equal(soft_night, soft_day), "Earth's day and night must remain distinct during fast scrubs"
        assert np.all(np.abs((soft_night - soft_day) - 0.28 * (lit - day)) <= 2)
        GL.glUniform1f(uniform("u_timeline_light"), 1.0)
        assert np.array_equal(lit, lit_exposure(-150e6, 1))

        # Satellite composite is confined to the orbital natural view, even
        # when day/night shading is disabled. Flat and close maps stay intact.
        flat = lit_exposure(150e6, 0, 0, 1)
        close = lit_exposure(150e6, 0, 1, 4)
        GL.glActiveTexture(GL.GL_TEXTURE13)
        marble = texture(GL.GL_RGB8, GL.GL_RGB, GL.GL_UNSIGNED_BYTE,
                         np.full((4, 8, 3), [32, 60, 180], dtype=np.uint8))
        GL.glUniform1i(uniform("u_day_map"), 13)
        GL.glUniform1i(uniform("u_blue_marble"), 1)
        assert np.array_equal(flat, lit_exposure(150e6, 0, 0, 1))
        assert np.array_equal(close, lit_exposure(150e6, 0, 1, 4))
        assert lit_exposure(150e6, 0, 1, 1, exposure=0.)[center, 2] > 155
        assert lit_exposure(-150e6, 0, 1, 1)[center].max() < 9
        GL.glUniform1i(uniform("u_blue_marble"), 0)
        GL.glDeleteTextures([marble])
        GL.glActiveTexture(GL.GL_TEXTURE5)
        check_eclipse_horizon(raster, draw, center, height // 2, textures[0])
        GL.glDeleteTextures([night_texture])

        check_raised_terrain(raster, vao, len(grid), width, height, textures[1], args.output)
        check_raised_terrain(raster, vao, len(grid), width, height, textures[1], args.output, lunar=True)
        check_draped_vectors(root, raster, vao, len(grid), width, height, textures[1], args.output)
        check_vectors(vectors, width, height, args.output)
        timings = warm_frame_timings(draw)
        check_sky_sizes(root, width, height)
        check_star_trails(root, width, height)
        check_moon_view(root, width, height)
        check_world_view(root, width, height, args.output)
        check_constellation_projection(root, width, height)
        check_catalog_stars(root, width, height)
        assert GL.glGetError() == GL.GL_NO_ERROR
        report = {"renderer": renderer, "viewport": [width, height], "shader_programs_linked": 8,
            "catalog_star_flux_and_parallax_checked": True,
            "sky_sizing_checked": True, "natural_terrain_tone_checked": True,
            "timeline_star_trails_checked": True,
            "raster_scenarios": len(images), "night_lighting_checked": True, "vector_scenarios": 2,
            "timeline_lighting_checked": True,
            "raised_terrain_checked": True, "tilted_lake_mask_checked": True, "draped_vectors_checked": True, "moon_view_checked": True,
            "signed_lunar_relief_checked": True,
            "world_ring_occlusion_checked": True,
            "ring_optical_profiles_and_filtering_checked": True,
            "blue_marble_transition_checked": True,
            "edge_on_ring_thickness_checked": True,
            "clipped_world_projection_checked": True,
            "planetary_haze_checked": True,
            "distant_planet_albedo_checked": True,
            "shared_sky_and_solar_emission_checked": True,
            "warm_frame_median_ms": statistics.median(timings),
            "warm_frame_p95_ms": sorted(timings)[int(len(timings) * 0.95)]}
        (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))
        GL.glDeleteTextures(textures)
        GL.glDeleteBuffers(1, [buffer])
        GL.glDeleteVertexArrays(1, [vao])
        GL.glDeleteProgram(raster)
        GL.glDeleteProgram(vectors)
    finally:
        EGL.eglMakeCurrent(display, EGL.EGL_NO_SURFACE, EGL.EGL_NO_SURFACE, EGL.EGL_NO_CONTEXT)
        EGL.eglDestroyContext(display, ctx)
        EGL.eglDestroySurface(display, surface)
        EGL.eglTerminate(display)


if __name__ == "__main__":
    main()
