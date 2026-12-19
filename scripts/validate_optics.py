#!/usr/bin/env python3
"""Compare the public Rust optics API with independent numerical references.

Run from any directory with NumPy and SciPy. Pass --lightpipes to require a
second propagation solver, --poppy for Noll modes and matrix diffraction,
and --mitsuba for polarized interfaces.
Calculations use mm, centered samples and exp(-i wt).
The example writes arrays to stdout and does not open a desktop application.
"""

import argparse
import json
from pathlib import Path
import subprocess

import numpy as np
from scipy import fft, interpolate, linalg, ndimage, optimize, signal


ROOT = Path(__file__).resolve().parents[1]
N = 64
DX = 0.0125
WAVELENGTH = 532e-6
TAU = 2 * np.pi
F1, F2 = 80.0, 120.0
POINTS = [(31, 34, [1, 0.2, 0.35, -0.4]), (13, 17, [2, -1.2, 0, 1.6])]


def check(name, measured, reference, limit=2e-10):
    error = linalg.norm(np.asarray(measured) - reference)
    relative = error / max(linalg.norm(np.asarray(reference)), 1e-30)
    print(f"{name:43s} relative error {relative:.3e}    limit {limit:.1e}")
    if not np.isfinite(relative) or relative > limit:
        raise AssertionError(name)


def samples(table):
    z = np.asarray(table)
    return (z[:, 0] + 1j * z[:, 1]).reshape(N, N)


def field(data, name, reference, spacing=DX, limit=2e-10):
    record = data[name]
    np.testing.assert_allclose(record["pitch_mm"], spacing, rtol=2e-13, atol=0)
    check(name, samples(record["z"]), reference, limit)


def coordinates(pitch):
    return np.meshgrid((np.arange(N) - N // 2) * pitch, (np.arange(N) - N // 2) * pitch)


def ft(a):
    return fft.fftshift(fft.fft2(fft.ifftshift(a)))


def ift(a):
    return fft.fftshift(fft.ifft2(fft.ifftshift(a)))


def integral(a, z, d):
    # Direct separable Fresnel integral with the distance chosen so that
    # input and detector sample pitches agree. No FFT is used here.
    x = (np.arange(N) - N // 2) * d
    w = np.exp(1j * np.pi * (x[:, None] - x) ** 2 / (WAVELENGTH * z))
    scale = np.exp(1j * TAU * z / WAVELENGTH) * d**2 / (1j * WAVELENGTH * z)
    return (w @ a @ w.T) * scale


def windowed_spectrum(data, a):
    """SciPy's zoom FFT uses samples at indices 0..n-1. Compensate the origin."""
    count, step = 73, 0.437
    result = a
    for axis, offset in [(-1, -2.4), (-2, 4.8)]:
        start = offset - (count // 2) * step
        bins = start + step * np.arange(count)
        result = signal.zoom_fft(result, [start, start + count * step], m=count, fs=N, axis=axis)
        carrier = np.exp(1j * TAU * bins * (N // 2) / N) / np.sqrt(N)
        result *= carrier if axis == -1 else carrier[:, None]
    z = np.asarray(data["zoom"])
    check("SciPy zoom FFT · offset pupil", z[:, 0] + 1j * z[:, 1], result.ravel())


def hats(length):
    """Integrate all three linear interpolation weights exactly over each source pixel."""
    edge = np.linspace(-1, 1, length + 1)
    offsets = edge[None, :] - np.array([[-1], [0], [1]])
    def ramp(x):
        return np.maximum(x, 0)**2

    integral = 0.5 * (ramp(offsets + 1) - 2 * ramp(offsets) + ramp(offsets - 1))
    return np.diff(integral) * (length / 2)


def camera(data):
    """Whole-array convolution, no projection mesh, clipping algorithm or tiles."""
    height, width = 93, 537
    ids = np.arange(height * width).reshape(height, width)
    source = ((137 * ids + 312) % 1031).astype(np.float32) / np.float32(1031)
    result = np.zeros((height, width))
    wx, wy = hats(width), hats(height)
    x, y = np.meshgrid(np.arange(-5, 6), np.arange(-5, 6))
    power = 0.0
    for u in [-1, 0, 1]:
        for v in [-1, 0, 1]:
            dx = (x + 0.3 * y - 1.1 * u) / (1.4 + 0.4 * v)
            dy = (y + 0.7 * v) / (1.2 + 0.3 * u)
            kernel = np.exp(-0.5 * (dx**2 + dy**2))
            illumination = source * np.outer(wy[v + 1], wx[u + 1]) * (1 - 0.2 * u**2 - 0.35 * v**2)
            power += illumination.sum()
            result += signal.fftconvolve(illumination[::-1, ::-1], kernel / kernel.sum(), mode="same")
    check("SciPy · field-dependent sensor", data["intensity"], result.ravel(), limit=5e-8)
    flux = np.array([source.sum(dtype=np.float64), power, result.sum()]) * 0.025**2
    check("SciPy · integrated camera flux", data["power"], flux, limit=2e-10)


def angular(data):
    """Image-space translation and 4D linear interpolation on an offset pupil."""
    d, depth, pitch = 87.0, 8.3, 0.23
    x, y = np.meshgrid(np.arange(23), np.arange(14))
    xy = np.stack((x - 11.0, y - 6.5), axis=-1) * pitch
    us = 1.4 + 3.4 * (np.arange(4) - 1.5)
    vs = -0.7 + 4.2 * (np.arange(3) - 1.0)
    views = np.empty((3, 4, 14, 23, 4), dtype=np.float64)
    expected = np.zeros((14, 23, 4))
    for j, v in enumerate(vs):
        for i, u in enumerate(us):
            power = 0.52 + 0.31 * np.cos(1.3*x - 0.4*y + 0.7*u) + 0.07 * np.sin(v - 0.74*y)
            views[j, i] = np.stack([
                power,
                power * 0.52 * np.sin(0.73*x + 0.2*v),
                power * 0.62 * np.cos(0.2*x - 0.44*u),
                power * 0.34 * np.sin(v+y),
            ], axis=-1)
            if np.hypot(u - 2.1, v - 0.3) > 5.7:
                continue
            delta = np.array([u, v]) - xy * (d-depth) / d
            r2 = np.sum(delta**2, axis=-1) + (d-depth)**2
            weight = 3.4 * 4.2 * (d-depth)**2 / r2**2
            translated = ndimage.shift(
                views[j, i], [v * depth / (d-depth) / pitch, u * depth / (d-depth) / pitch, 0],
                order=1, mode="grid-constant",
            )
            expected += weight[..., None] * translated
    expected = expected[..., None] * np.array([1.0, 0.75, 0.4])
    check("SciPy refocus and pupil radiometry", data["refocus"], expected.reshape(-1, 4, 3), 1e-7)

    # Intersect a ray to a nearer aim point with the original camera plane.
    uv = xy + (np.array([0.6, -0.37]) - xy) * (d / 41.0)
    grid = (vs, us, np.arange(14), np.arange(23))
    view = interpolate.RegularGridInterpolator(grid, 0.75 * views, bounds_error=False, fill_value=0)
    emitted = view((uv[..., 1], uv[..., 0], y, x))
    check("SciPy 4D radiance lookup", data["launched"], emitted.reshape(-1, 4), 1e-7)


def free_space(data, a, lightpipes):
    z = 8.7
    u, v = coordinates(1 / (N * DX))
    rho2 = u**2 + v**2
    spectrum = ft(a)
    fresnel = np.exp(1j * TAU * z * (1 / WAVELENGTH - WAVELENGTH * rho2 / 2))
    field(data, "fresnel", ift(spectrum * fresnel))
    field(data, "integral", integral(a, DX**2 * N / WAVELENGTH, DX))
    kz = np.sqrt(1 / WAVELENGTH**2 - rho2)
    field(data, "angular", ift(spectrum * np.exp(1j * TAU * z * kz)))
    # Adjacent samples must not differ in phase by more than pi along
    # either Fourier axis, using the local phase gradient.
    valid = np.maximum(np.abs(u), np.abs(v)) * 100 / kz <= N * DX / 2
    field(data, "bounded", ift(spectrum * np.exp(1j * TAU * 100 * kz) * valid), limit=1e-9)
    d = 800
    pitch = WAVELENGTH * d / (N * DX)
    x, y = coordinates(pitch)
    far = spectrum * DX**2 / (1j * WAVELENGTH * d)
    far *= np.exp(1j * TAU * (d + (x * x + y * y) / (2 * d)) / WAVELENGTH)
    field(data, "fraunhofer", far, pitch, limit=5e-9)

    if lightpipes:
        import LightPipes as lp

        beam = lp.Begin(N * DX * lp.mm, 532 * lp.nm, N)
        beam.field = a.copy()
        out = lp.Forvard(beam, z * lp.mm).field
        actual = samples(data["fresnel"]["z"])
        # LightPipes 2.1.5 Forvard rounds pi to 3.141592654 for the
        # legacy propagation phase. Report the absolute piston separately.
        piston = np.angle(np.vdot(out, actual))
        print(f"LightPipes {lp.__version__} carrier difference {piston:+.3e} rad")
        if abs(piston) > 2e-5:
            raise AssertionError("LightPipes propagation piston")
        check("LightPipes Forvard · complex envelope", actual, out * np.exp(1j * piston), 2e-9)
        check("LightPipes Forvard · irradiance", abs(actual) ** 2, abs(out) ** 2, 2e-9)


def cover_disk(x, y, radius):
    # Independently integrate each boundary cell as vertical slices.
    # Split at all intersections with a horizontal pixel edge.
    from scipy.integrate import quad

    half = DX / 2
    distance = np.hypot(x, y)
    area = (distance < radius).astype(float)
    for row, col in np.argwhere(abs(distance - radius) <= DX):
        x0, y0 = x[row, col], y[row, col]
        a, b = x0 - half, x0 + half
        c, d = y0 - half, y0 + half
        roots = [np.sqrt(max(0, radius**2 - t**2)) for t in (c, d)]
        limits = [v for t in [*roots, radius] for v in (-t, t) if a < v < b]

        def height(u):
            chord = np.sqrt(max(0, radius**2 - u**2))
            return max(0, min(d, chord) - max(c, -chord))

        value, _ = quad(height, a, b, points=limits, epsabs=DX**2 * 1e-12, epsrel=1e-12)
        area[row, col] = value / DX**2
    return area


def finite_relay(data, a):
    # Four direct-space diffraction integrals at the balanced pitch.
    # Physical propagation distances differ from both focal lengths.
    z = N * DX**2 / WAVELENGTH
    x, y = coordinates(DX)
    mask = np.exp(-(np.hypot(x, y) / 0.19)**4 + 1j * (15 * x - 26 * x * y))

    def pupil(focal, radius, dx, dy, defocus, coma):
        u, v = x - dx, y - dy
        rho2 = (u**2 + v**2) / radius**2
        opd = np.sqrt(3) * defocus * (2 * rho2 - 1)
        opd += np.sqrt(8) * coma * (3 * rho2 - 2) * u / radius
        path = opd / 1000 - (u**2 + v**2) / (2 * focal)
        return cover_disk(u, v, radius) * np.exp(1j * TAU * path / WAVELENGTH)

    def half(obj, lens):
        return integral(integral(obj, z, DX) * lens, z, DX)

    first = pupil(0.94 * z, 0.2753, 0.02, -0.027, 0.016, -0.011)
    second = pupil(1.09 * z, 0.2594, -0.038, 0.015, -0.009, 0.021)
    front = half(a, first)
    image = half(front * mask, second)
    field(data, "plane", front, DX, 2e-9)
    field(data, "detector", image, DX, 2e-9)

    # No random phases, eigenvector factorization or shift invariance.
    # Each independent point has its own 2×2 impulse response.
    h = pupil_matrix(mask, DX, True)
    before = np.zeros_like(h)
    after = np.zeros_like(h)
    for row, col, state in POINTS:
        point = np.zeros((N, N))
        point[row, col] = 1
        arm = half(point, first)
        source = np.einsum("k,kij->ij", state, SIGMA) / 2
        before += abs(arm[..., None, None])**2 * source
        response = np.empty_like(h)
        for i, j in np.ndindex((2, 2)):
            response[..., i, j] = half(arm * h[..., i, j], second)
        after += response @ source @ response.conj().swapaxes(-1, -2)
    for key, predicted in [("pupil_stokes", before), ("image_stokes", after)]:
        expected = np.einsum("xyij,kji->xyk", predicted, SIGMA).real.reshape(-1, 4)
        measured = np.asarray(data[key])
        for i, symbol in enumerate("IQUV"):
            check(f"Finite 4f · {key} · {symbol}", measured[:, i], expected[:, i], 2e-9)
    if not 0 <= data["relative_error"] < 1e-13:
        raise AssertionError("Orthogonal phase cycles should agree to roundoff")


def etalon(cases):
    # Integrate monochromatic Airy transmission against optical frequency
    # on the real axis. Supply peak locations so narrow peaks are resolved.
    from scipy.integrate import quad

    reference = []
    for r, overlap, length, opd, _ in cases:
        phase = TAU * (opd / WAVELENGTH - round(opd / WAVELENGTH))
        sigma = 1000 * opd / length
        finesse = 4 * r / (1 - r)**2

        def integrand(x):
            line = 1 / (1 + finesse * np.sin((phase + sigma * x) / 2)**2)
            return line * np.exp(-x * x / 2) / np.sqrt(TAU)

        peaks = (TAU * np.arange(-12, 13) - phase) / sigma
        resolved = [x for x in peaks if abs(x) < 10]
        power, _ = quad(integrand, -10, 10, points=resolved, epsabs=1e-13, limit=500)
        reference.append(overlap * power + (1 - overlap) * (1 - r) / (1 + r))
    check("Etalon · direct spectral integral", np.asarray(cases)[:, -1], reference, 2e-10)


def lens(a, f, d):
    return ft(a) * d**2 * np.exp(1j * TAU * 2 * f / WAVELENGTH) / (1j * WAVELENGTH * f)


def relay(data, a):
    step = WAVELENGTH * F1 / (N * DX)
    x, y = coordinates(step)
    pupil = np.hypot(x - 0.08, y + 0.035) < 0.64
    h = pupil * (0.8 + 0.18 * x) * np.exp(1j * (3 * x + 1.25 * y**2))
    first = lens(a, F1, DX)
    field(data, "fourier", first, step, 1e-9)
    image = lens(first * h, F2, step)
    magnification = F2 / F1
    field(data, "image", image, DX * magnification, 2e-9)
    psf = abs(ft(h)) ** 2
    psf /= psf.sum()
    field(data, "psf", psf, DX * magnification)
    # Pupil autocorrelation directly in real space. Compare complex OTF,
    # including asymmetric phase, at positive and negative displacements.
    otf = samples(data["otf"])
    norm = np.vdot(h, h)
    for i, j in [(0, 0), (1, 0), (-5, 2), (3, 13), (-2, -16)]:
        correlation = np.vdot(np.roll(h, (-i, -j), axis=(0, 1)), h) / norm
        check(f"OTF autocorrelation ({i}, {j})", otf[i + N // 2, j + N // 2], correlation)
    # Direct weighted sum of translated point responses avoids any FFT
    # sign, normalization or indexing assumptions in the convolution.
    incoherent = np.zeros_like(psf)
    for row, column in np.ndindex(a.shape):
        shift = (N // 2 - row, N // 2 - column)
        incoherent += abs(a[row, column]) ** 2 * np.roll(psf, shift, axis=(0, 1))
    incoherent *= (abs(h) ** 2).mean() / magnification**2
    detected = 0.37 * abs(image) ** 2 + 0.63 * incoherent
    check("Partially coherent intensity · direct sum", data["detected"], detected.ravel())
    # Independent input points have a spatially uniform Fourier irradiance.
    independent = np.sum(abs(a) ** 2) * DX**2 / (N * step) ** 2
    field(data, "rms_fourier", np.sqrt(0.37 * abs(first) ** 2 + 0.63 * independent), step)
    field(data, "rms_image", np.sqrt(detected), DX * magnification)
    return h


# Hermitian coherency matrix basis, V = 2 Im(P conj(S)).
SIGMA = np.array(
    [[[1, 0], [0, 1]], [[1, 0], [0, -1]], [[0, 1], [1, 0]], [[0, -1j], [1j, 0]]]
)


def rotation(degrees):
    a = np.deg2rad(degrees)
    return np.array([[np.cos(a), -np.sin(a)], [np.sin(a), np.cos(a)]])


def pupil_matrix(mask, pitch, spiral):
    # Construct the full 2x2 space-dependent Jones matrix directly.
    chi = np.deg2rad(14)
    axis = rotation(21) @ np.array([np.cos(chi), 1j * np.sin(chi)])
    x, y = coordinates(pitch)
    angle = -1.5 * np.arctan2(-y - 0.034, x - 0.012) if spiral else np.zeros_like(x)
    local = np.moveaxis(rotation(np.rad2deg(angle)), (0, 1), (2, 3)) @ axis
    projector = local[..., :, None] * local.conj()[..., None, :]
    h = mask[:, :, None, None] * projector
    return h + np.exp(1j * TAU * 130 / 532) * (np.eye(2) - projector)


def polarized(data, mask, a):
    for prefix in ["", "spiral_"]:
        h = pupil_matrix(mask, WAVELENGTH * F1 / (N * DX), bool(prefix))
        polarized_relay(data, h, a, prefix)


def polarized_relay(data, h, a, prefix):
    x, y = coordinates(DX)
    p = a * (0.5 + 2*x + 1j*(0.35 - 1.7*y))
    pair = np.stack([lens(a, F1, DX), lens(p, F1, DX)], axis=-1)
    result = np.einsum("xyij,xyj->xyi", h, pair)
    step = WAVELENGTH * F1 / (N * DX)
    for i, suffix in enumerate("sp"):
        field(data, prefix + "filtered_" + suffix, result[:, :, i], step, 1e-9)
        detector = lens(result[:, :, i], F2, step)
        field(data, prefix + "jones_" + suffix, detector, DX * F2 / F1, 2e-9)
    response = np.empty_like(h)
    for i, j in np.ndindex((2, 2)):
        response[:, :, i, j] = ft(h[:, :, i, j]) * (F1 / F2) / N**2
    psf = (abs(response) ** 2).sum(axis=(2, 3)) / 2
    field(data, prefix + "polar_psf", psf / psf.sum(), DX * F2 / F1)
    if prefix == "spiral_":
        partial_polarization(data["polarized_mixture"], h, a, response)
    predicted = np.zeros_like(response)
    for row, col, state in POINTS:
        arm = np.roll(response, (N // 2 - row, N // 2 - col), axis=(0, 1))
        source = np.einsum("k,kij->ij", state, SIGMA) / 2
        predicted += arm @ source @ arm.conj().swapaxes(-1, -2)
    expected = np.einsum("xyij,kji->xyk", predicted, SIGMA).real.reshape(-1, 4)
    for i, symbol in enumerate("IQUV"):
        check(f"{prefix}Jones matrix pupil · {symbol}", np.asarray(data[prefix + "stokes"])[:, i], expected[:, i])


def partial_polarization(measured, mask, a, response):
    """Propagate the coherency matrix directly without splitting its eigenvectors."""
    x, y = coordinates(DX)
    chi = np.deg2rad(-17)
    u = rotation(32) @ np.array([np.cos(chi), 1j * np.sin(chi)])
    covariance = 0.58 * np.outer(u, u.conj()) + 0.42 * np.eye(2) / 2
    output = np.zeros_like(response)
    for sign in [-1, 1]:
        tilt = (np.array([-0.08, 0.13]) + sign * 0.93 * rotation(27)[:, 0]) * 1e-3
        beam = a * np.exp(1j * TAU * (tilt[0] * x + tilt[1] * y) / WAVELENGTH)
        spectrum = lens(beam, F1, DX)
        transfer = np.empty_like(mask)
        for i, j in np.ndindex((2, 2)):
            transfer[:, :, i, j] = lens(mask[:, :, i, j] * spectrum, F2, WAVELENGTH * F1 / (N * DX))
        output += 0.335 * (transfer @ covariance @ transfer.conj().swapaxes(-1, -2))
    # Incoherent remainder convolves the inverted intensity with H W H†.
    psf = response @ covariance @ response.conj().swapaxes(-1, -2)
    image = np.roll(abs(a[::-1, ::-1])**2, (1, 1), axis=(0, 1))
    for i, j in np.ndindex((2, 2)):
        output[:, :, i, j] += 0.33 * ift(ft(image) * ft(psf[:, :, i, j]))
    expected = np.einsum("xyij,kji->xyk", output, SIGMA).real.reshape(-1, 4)
    for i, symbol in enumerate("IQUV"):
        check(f"Angular coherency matrix · {symbol}", np.asarray(measured)[:, i], expected[:, i])


def polarimeter(calibration):
    design = []
    black = []
    for analyzer in calibration["instrument"]:
        rotation_plate = rotation(analyzer["axis"])
        delay = np.deg2rad(analyzer["delay"][1])
        plate = rotation_plate @ np.diag([1, np.exp(1j * delay)]) @ rotation_plate.T
        analyze = rotation(analyzer["angle"])
        polar = analyze @ np.diag([1, np.sqrt(analyzer["leakage"])]) @ analyze.T
        system = polar @ plate
        gain = analyzer["exposure"] * analyzer["transmission"]
        response = np.trace(system @ SIGMA @ system.conj().T, axis1=-2, axis2=-1)
        design.append(response.real * gain / 2)
        black.append(analyzer["black"][1])
    a = np.asarray(design)
    observed = np.subtract(calibration["readings"], black)
    estimate, _, rank, singular = linalg.lstsq(a, observed)
    if rank != 4:
        raise AssertionError("Expected independent full-Stokes measurements")
    check("Calibrated analyzer least squares", calibration["fit"], estimate)
    check("Instrument condition", calibration["condition"], singular[0] / singular[-1])
    rms = np.sqrt(np.mean((a @ estimate - observed) ** 2))
    check("Analyzer residual", calibration["rms"], rms)
    weighted_polarimeter(calibration, a, observed)


def weighted_polarimeter(data, a, observed):
    # Perturb the original readings to differentiate the entire fit and
    # all angular observables independently of the Rust gradients.
    noise = 0.001 * np.asarray(data["scales"])
    design = a / noise[:, None]

    def solve(values):
        state = linalg.lstsq(design, values / noise, lapack_driver="gelsy")[0]
        i, q, u, v = state
        linear = np.hypot(q, u)
        psi = 0.5 * np.rad2deg(np.arctan2(u, q))
        chi = 0.5 * np.rad2deg(np.arctan2(v, linear))
        axis = np.deg2rad(66)
        predicted = 0.5 * (i + q * np.cos(axis) + u * np.sin(axis))
        return np.r_[state, linear / i, v / i, np.hypot(linear, v) / i, psi, chi, predicted]

    fit = solve(observed)[:4]
    chi2 = np.sum(((a @ fit - observed) / noise)**2) / (len(noise) - 4)
    check("Weighted full Stokes · QR", data["weighted"], fit)
    check("Weighted residual · reduced χ²", data["reduced_chi2"], chi2)
    step = 1e-4
    responses = np.array([
        (solve(observed + d) - solve(observed - d)) / (2 * step)
        for d in np.diag(noise * step)
    ])
    check("Stokes covariance · sensor perturbation", data["covariance"],
          responses[:, :4].T @ responses[:, :4], 1e-8)
    check("Polarization and analyzer uncertainties", data["precision"],
          linalg.norm(responses[:, 4:], axis=0), 1e-8)


def aberrated_pupil(data):
    import poppy
    from poppy import matrixDFT, zernike

    x, y = coordinates(DX)
    radius = np.hypot(x, y)
    support = (radius >= 0.047) & (radius < 0.194) & ~((x > 0.135) & (y > 0.032))
    amplitude = support * (0.85 + 0.5*x - 0.2*y)
    theta = np.arctan2(y, x)
    print(f"POPPY {poppy.__version__} · asymmetric annulus, 15 Noll modes")
    opd = sum(
        c * zernike.zernike1(j, rho=radius/0.2, theta=theta, outside=0.)
        for j, c in enumerate(data["coefficients_um"], 1)
    )
    pupil = amplitude * np.exp(1j * TAU * opd * 1e-3 / WAVELENGTH)
    field(data, "pupil", pupil)
    # POPPY 1.x increases phase with time and uses a positive exponent in
    # forward diffraction. Conjugate the input into that convention.
    mft = matrixDFT.MatrixFourierTransform(centering="FFTSTYLE")
    psf = np.abs(mft.perform(pupil.conj(), N, N)) ** 2
    ideal = np.abs(mft.perform(amplitude, N, N)) ** 2
    check("POPPY peak Strehl, same apodization", data["strehl"], psf.max()/ideal.max())
    # Optimize the continuous asymmetric field with a derivative-free
    # simplex, independent of the Rust Fourier-moment Newton update.
    def negative_peak(position):
        phase = -TAU * (position[0]*x + position[1]*y) / (N*DX)
        return -abs((pupil * np.exp(1j * phase)).sum()/amplitude.sum())**2

    start = np.array(np.unravel_index(psf.argmax(), psf.shape))[::-1] - N//2
    peak = optimize.minimize(negative_peak, start, method="Nelder-Mead",
                             options={"xatol": 1e-10, "fatol": 1e-13})
    if not peak.success:
        raise AssertionError(peak.message)
    pitch = WAVELENGTH * 81.3 / (N * DX)
    check("SciPy local maximum · subpixel Strehl", data["refined_strehl"], -peak.fun)
    check("SciPy spot displacement · mm", data["offset_mm"], peak.x*pitch, 2e-7)
    psf /= psf.sum()
    field(data, "psf", psf, WAVELENGTH * 81.3 / (N * DX))
    check("POPPY PSF · complex OTF", samples(data["otf"]), ft(psf))
    x, y = coordinates(1)
    energy = [psf[x*x + y*y <= r*r].sum() for r in range(N // 2 + 1)]
    check("POPPY PSF · encircled energy", data["encircled"], energy)


def film_reference(case, pol):
    """Convert tmm electric fields to propagating flux and deposited power."""
    import tmm

    b = complex(*case["b"])
    indices = [case["a"], *(complex(*z) for z in case["indices"]), b]
    thicknesses = [np.inf, *case["depths"], np.inf]
    ref = tmm.coh_tmm(pol, indices, thicknesses, np.deg2rad(case["angle"]), case["nm"])
    film_heat = tmm.absorp_in_each_layer(ref)[1:-1]
    transmitted = 0j
    if b.imag == 0 and abs(ref["th_list"][-1].imag) < 1e-12 and ref["T"] > 0:
        transmitted = np.sqrt(ref["T"]) * np.exp(1j * np.angle(ref["t"]))
    return ref["r"], transmitted, film_heat, ref["T"] if b.imag else 0


def coated_surfaces(cases):
    errors = {key: [] for key in ("r", "t", "film loss", "substrate heat")}
    for case in cases:
        for j, pol in enumerate("sp"):
            r, t, heat, substrate = film_reference(case, pol)
            errors["r"].append(abs(complex(*case["r"][j]) - r))
            errors["t"].append(abs(complex(*case["t"][j]) - t))
            errors["film loss"].extend(abs(np.asarray(case["heat"])[:, j] - heat))
            errors["substrate heat"].append(abs(case["substrate"][j] - substrate))
    for quantity, values in errors.items():
        maximum = np.max(values)
        print(f"tmm · {quantity} · {len(values)} values, max error {maximum:.3e}")
        if not np.isfinite(maximum) or maximum > 5e-11:
            raise AssertionError(quantity)


def interfaces(cases):
    import mitsuba as mi
    from drjit.scalar import Complex2f

    mi.set_variant("scalar_rgb")
    # Mitsuba uses n - ik and the conjugate temporal phasor. Reverse V
    # on both sides of the Mueller operator to use the workbench frame.
    convert = np.diag([1, 1, 1, -1])
    errors = {"amplitude": [], "reflection": [], "transmission": []}
    for case in cases:
        n, k, cosine = case["n"], case["k"], case["cos"]
        eta = Complex2f(n, -k)
        rs, rp, *_ = mi.fresnel_polarized(cosine, eta)
        expected = [[v.real, -v.imag] for v in (rs, rp)]
        errors["amplitude"].append(np.subtract(case["amplitudes"], expected))
        matrices = {"reflection": mi.mueller.specular_reflection(cosine, eta)}
        if not k:
            matrices["transmission"] = mi.mueller.specular_transmission(cosine, n)
        for name, matrix in matrices.items():
            expected = convert @ np.array(matrix) @ convert
            errors[name].append(np.asarray(case[name]).T - expected)
    for name, rows in errors.items():
        maximum = np.abs(rows).max()
        print(f"Mitsuba {mi.__version__} · {name} · {len(rows)} cases, max error {maximum:.3e}")
        if not np.isfinite(maximum) or maximum > 2e-6:
            raise AssertionError(f"Mitsuba {name} outside float32 tolerance")


def facet_response(mi, dist, wi, m, metal):
    """Evaluate reflection and transmission for one quadrature direction."""
    x, y, z = map(float, m)
    cosine, sine = float(wi.z), float(wi.x)
    c = sine * x + cosine * z
    wo = mi.reflect(wi, m)
    gr = dist.smith_g1(wo, m) if wo.z > 0 else 0.0
    r, ct, _, etai = mi.fresnel(c, 1.5)
    wt = mi.refract(wi, m, ct, etai)
    gt = dist.smith_g1(wt, m) if wt.z < 0 else 0.0
    rs, rp, *_ = mi.fresnel_polarized(c, metal)
    # Project a fixed incident E along Y onto the facet S axis.
    sy = cosine * x - sine * z
    s2 = sy**2 / (sy**2 + y**2)
    s_power = rs.real**2 + rs.imag**2
    p_power = rp.real**2 + rp.imag**2
    polarized = s_power * s2 + p_power * (1 - s2)
    return np.array([
        x, y, z, gr, gr * r, gt * (1 - r),
        gr * mi.fresnel_conductor(c, metal), gr * polarized,
    ])


def hemisphere(mi, order=112, slices=256):
    """Gauss quadrature in cos(theta), periodic midpoint rule in azimuth."""
    nodes, weights = np.polynomial.legendre.leggauss(order)
    phi = (np.arange(slices) + 0.5) * TAU / slices
    azimuths = list(zip(np.cos(phi).tolist(), np.sin(phi).tolist()))
    for z, weight in zip(((nodes + 1) / 2).tolist(), weights.tolist()):
        radius = (1 - z * z) ** 0.5
        for a, b in azimuths:
            yield mi.Vector3f(radius * a, radius * b, z), weight * TAU / (2 * slices)


def rough_interfaces(cases):
    """Integrate the Mitsuba visible-normal PDF directly over solid angle."""
    import mitsuba as mi
    from drjit.scalar import Complex2f

    mi.set_variant("scalar_rgb")
    metal = Complex2f(0.25, -3.1)
    directions = list(hemisphere(mi))
    for case in cases:
        alpha, cosine = case["alpha"], case["cos"]
        dist = mi.MicrofacetDistribution(mi.MicrofacetType.GGX, alpha, True)
        sine = (1 - cosine**2) ** 0.5
        wi = mi.Vector3f(sine, 0, cosine)
        means = np.zeros(8)
        mass = 0.0
        for m, weight in directions:
            probability = dist.pdf(wi, m) * weight
            if probability <= 0:
                continue
            mass += probability
            means += probability * facet_response(mi, dist, wi, m, metal)
        error = np.abs(means - case["means"])
        print(f"Mitsuba GGX α={alpha:.2f}, cos={cosine:.2f} · PDF integral {mass:.7f}, "
              f"max absolute error {error.max():.3e}")
        if abs(mass - 1) > 2e-4 or not np.all(error < 4e-4):
            raise AssertionError(f"GGX angular moments or throughput disagree: {error}")


def phase_design(result, a):
    """Quantized projection with a dense matrix instead of FFT plans."""
    x, y = coordinates(DX)
    u = np.arange(N) - N // 2
    f = np.exp((-1j * TAU / N) * np.outer(u, u)) / np.sqrt(N)
    pupil = a + 0.55 * np.exp(1j * (5.31 * x - 3.71 * y))
    pupil /= linalg.norm(pupil)
    active = (abs(x) < 0.29) & (abs(y) < 0.32)
    target = np.exp(-((x + 0.041) / 0.049) ** 2 - ((y - 0.067) / 0.036) ** 2)
    target /= target[active].sum()
    codes = np.zeros_like(target)
    results = []
    for _ in range(10):
        image = f @ (pupil * np.exp((1j * TAU / 256) * codes)) @ f.T
        power = abs(image) ** 2
        fraction = power[active].sum()
        known = target[active]
        p = power[active] / fraction
        results.append((
            fraction, linalg.norm(np.sqrt(p) - np.sqrt(known)),
            linalg.norm(p - known) / linalg.norm(known), codes, power,
        ))
        y = np.where(active, 0.42 * np.sqrt(target) * np.exp(1j * np.angle(image)), 0.58 * image)
        back = f.conj().T @ y @ f.conj()
        codes = (np.rint(32 * np.angle(back / pupil) / TAU) % 32) * 8
    chosen = min(results, key=lambda r: r[1])
    check("Phase design · convergence and efficiency", result["history"], np.array([r[:3] for r in results]))
    np.testing.assert_array_equal(result["codes"], chosen[3].ravel())
    check("Phase design · discrete mask replay", result["power"], chosen[4].ravel())


def camera_pupil():
    # An independent weighted plane fit and tent projection. Work in waves
    # throughout, with arrays of 2x2 matrices in the global transverse axes.
    u, v = np.meshgrid(np.arange(-15, 16), np.arange(-15, 16))
    disk = u**2 + v**2 <= 225
    x, y = u[disk] / 15, v[disk] / 15
    qx = -0.06 * x * (1 + 0.035 * (1 - x*x) * (y - 0.3))
    qy = -0.06 * y
    phase = 0.24 * (x - 0.2) * (y + 0.7)
    diagonal = np.zeros((x.size, 2, 2), complex)
    diagonal[:, 0, 0] = 0.91
    diagonal[:, 1, 1] = 0.66 * np.exp(1j * TAU * phase)
    j = (rotation(22*y - 13).transpose(2, 0, 1) @ diagonal
         @ rotation(-37*x).transpose(2, 0, 1))
    rms = np.sqrt((abs(j)**2).sum(axis=(1, 2)) / 2)
    power = (0.8 + 0.2*x) * rms**2 / x.size
    turns = (0.22 * (x*x + y*y) + 0.07 * x*x*y
             - 0.5 * 0.037 * (qx*qx + qy*qy) / 550e-6)
    a = np.stack([qx, qy, np.ones_like(x)], axis=1)
    root = np.sqrt(power)
    fit = linalg.lstsq(a * root[:, None], turns * root)[0]
    residual = turns - a @ fit
    b = np.zeros((N, N))
    opd = np.zeros_like(b)
    pupil = np.zeros((N, N, 2, 2), complex)
    px, py = N / 2 - qx / 0.004, N / 2 - qy / 0.004
    for dx, dy in np.ndindex((2, 2)):
        ix = px.astype(int) + dx
        iy = py.astype(int) + dy
        w = power * (1 - abs(px - ix)) * (1 - abs(py - iy))
        np.add.at(b, (iy, ix), w)
        np.add.at(opd, (iy, ix), w * residual)
        np.add.at(pupil, (iy, ix), (w / rms)[:, None, None] * j)
    active = b > 0
    factor = np.exp(1j * TAU * opd[active] / b[active]) / np.sqrt(b[active])
    pupil[active] *= factor[:, None, None]
    # Tilt supplies an off-center detector intercept in units of λ/(N Δq).
    return pupil, power.sum(), -fit[:2] * (N * 0.004)


def camera_vector(data):
    pupil, power, offset = camera_pupil()
    loss = 1 - (abs(pupil)**2).sum() / (2 * power)
    check("Camera · Jones binning loss", data["averaging_loss"], loss, 3e-10)
    points = np.arange(N) - N / 2
    d = np.exp(-1j * TAU * np.outer(points, points) / N) / np.sqrt(N)
    h = np.empty_like(pupil)
    for i, j in np.ndindex((2, 2)):
        h[:, :, i, j] = d @ pupil[:, :, i, j] @ d.T
    op = np.asarray(data["operator"])
    check("Camera · complex amplitude PSF", op[..., 0] + 1j * op[..., 1], h.reshape(-1, 4))
    source = np.einsum("k,kij->ij", [1, -0.41, 0.33, 0.58], SIGMA) / 2
    light = h @ source @ h.conj().swapaxes(-1, -2)
    states = np.einsum("xyij,kji->xyk", light, SIGMA).real.reshape(-1, 4)
    for i, symbol in enumerate("IQUV"):
        check(f"Camera · Stokes {symbol} at focus", np.asarray(data["states"])[:, i], states[:, i])
    chi = np.deg2rad(14)
    axis = rotation(-27) @ np.array([np.cos(chi), 1j * np.sin(chi)])
    value = (axis.conj() @ light @ axis).real
    incident = pupil @ source @ pupil.conj().swapaxes(-1, -2)
    upper = (axis.conj() @ incident @ axis).real
    assert upper.shape == value.shape == (N, N)
    peak = (np.sqrt(np.maximum(0, upper)).sum() / N)**2
    check("Camera · analyzed gain", data["gain"], value.sum())
    check("Camera · analyzed peak", data["peak"], value.max() / peak)
    from scipy.ndimage import map_coordinates

    pitch = 550e-6 / (N * 0.004)
    psf = value / value.sum()
    field(data, "psf", psf, pitch)
    otf = np.fft.fftshift(np.fft.fft2(np.fft.ifftshift(psf)))
    fx, fy, re, im = np.asarray(data["otf"]).T
    coords = np.stack([fy, fx]) * (N * pitch) + N / 2
    pixel = np.sinc(fx * 0.004) * np.sinc(fy * 0.004)
    check("Camera · sparse polarized OTF", re + 1j*im, pixel * map_coordinates(otf, coords, order=1))
    vector_photo(data["photo"], h, offset)


def projected_hats(length, shift):
    # Independently intersect the source intervals with a one-pixel-padded
    # detector. The central source pixel straddles the middle field knot.
    assert abs(shift) < 1
    edges = np.arange(length)
    detector = (np.arange(length + 2) - 1)[:, None]
    result = np.zeros((3, length+2, length))
    for begin in (0, length/2):
        a = np.maximum(edges, begin)
        b = np.minimum(edges+1, begin+length/2)
        mid = (a+b) / length - 1
        hat = np.maximum(0, 1-abs(np.arange(-1, 2)[:, None] - mid))
        lo = length - b + shift
        hi = length - a + shift
        width = np.maximum(0, np.minimum(detector+1, hi) - np.maximum(detector, lo))
        result += hat[:, None, :] * width
    return result


def vector_photo(data, h, offset):
    # Build the full spatial Mueller function for each field point.
    # Convolve each real entry over the entire image with no tile packing.
    height, width = 71, 533
    k = np.arange(width * height).reshape(height, width)
    i = ((71*k + 139) % 617) / 617
    a = 0.031 * k
    source = np.stack((i, 0.51*i*np.cos(a), 0.51*i*np.sin(a),
                       0.73*i*np.cos(1.4*a)), axis=-1).astype(np.float32)
    result = np.zeros(source.shape)
    transmitted = 0.0
    wx = projected_hats(width, offset[0])
    wy = projected_hats(height, offset[1])
    box = np.sinc(fft.fftfreq(N))**2
    integration = np.outer(box, box)
    for row, col in np.ndindex((3, 3)):
        local = rotation(34*(col-1) + 19*(row-1)) @ h
        object_light = np.einsum("ip,pqc,jq->ijc", wy[row], source, wx[col], optimize=True)
        for j in range(4):
            kernel = local @ (SIGMA[j] / 2) @ local.conj().swapaxes(-1, -2)
            stokes = np.einsum("xyab,kba->kxy", kernel, SIGMA).real
            transmitted += stokes[0].sum() * object_light[:, :, j].sum()
            for c in range(4):
                psf = fft.ifft2(fft.fft2(stokes[c]) * integration).real
                # Split the sample at the periodic boundary into two halves.
                extended = np.pad(psf, ((0, 1), (0, 1)), mode="wrap")
                extended[[0, -1], :] /= 2
                extended[:, [0, -1]] /= 2
                blurred = signal.fftconvolve(object_light[..., j], extended, mode="same")
                result[..., c] += blurred[1:-1, 1:-1]
    measured = np.asarray(data["states"]).reshape(result.shape)
    for j, label in enumerate("IQUV"):
        check(f"SciPy · Mueller photo {label}", measured[..., j], result[..., j], 2e-7)
    flux = [source[..., 0].sum(dtype=np.float64), transmitted, result[..., 0].sum()]
    check("SciPy · Mueller camera flux", data["flux"],
          np.array(flux) * (550e-6 / (N * 0.004))**2, 5e-8)


def cavity_ports(rows):
    # Explicit monochromatic sums integrated over the source spectrum.
    # The incoherent fraction includes self terms only.
    from scipy.integrate import quad_vec

    expected = []
    for r, s, visits, detuning, overlap, length, *_ in rows:
        a = np.sqrt(r*s)
        sigma = (121.5 + detuning) * 0.532 / length if length else 0
        prompt = 1j * np.sqrt(r)
        t, u = 1-r, 1-s
        orders = np.arange(visits)
        diagonal = (a**(2*orders)).sum()
        independent = np.array([t*u*diagonal, r + t*t*s*diagonal, t*u / (1-r*s)])

        def integrand(x):
            # The reflection from either side of a splitter has phase +π/2.
            trip = np.exp(1j * (TAU * (0.5 + detuning) + sigma * x))
            series = ((-a * trip)**orders).sum()
            forward = t*u * abs(series)**2
            backward = abs(prompt + 1j * t * np.sqrt(s) * trip * series)**2
            steady = t*u / abs(1 + a * trip)**2
            return np.array([forward, backward, steady]) * np.exp(-x*x/2) / np.sqrt(TAU)

        shared = quad_vec(integrand, -10, 10, epsabs=1e-13, epsrel=1e-12)[0]
        expected.append(overlap*shared + (1-overlap)*independent)
    check("Cavity · both ports and steady state", np.asarray(rows)[:, -3:], expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lightpipes", action="store_true", help="also check LightPipes Forvard")
    parser.add_argument("--poppy", action="store_true", help="also check POPPY pupil optics")
    parser.add_argument("--tmm", action="store_true", help="also check complex film stacks against tmm")
    parser.add_argument("--mitsuba", action="store_true", help="also check Mitsuba interfaces")
    parser.add_argument("--offline", action="store_true", help="pass --offline to Cargo")
    args = parser.parse_args()
    command = ["cargo", "run", "--quiet", "--locked", "-p", "clip-optics", "--example", "reference"]
    if args.offline:
        command.append("--offline")
    data = json.loads(subprocess.check_output(command, cwd=ROOT))
    x, y = coordinates(DX)
    r = ((x - 0.067) / 0.082) ** 2 + ((y + 0.051) / 0.128) ** 2
    a = np.exp(-r + 1j * (TAU * (4 * x - 2.25 * y + 17 * x * y) + 0.2))
    field(data, "object", a)
    windowed_spectrum(data["camera"], a)
    camera(data["camera"])
    angular(data["lightfield"])
    phase_design(data["phase_design"], a)
    free_space(data, a, args.lightpipes)
    finite_relay(data["finite"], a)
    etalon(data["etalon"])
    cavity_ports(data["cavities"])
    camera_vector(data["vector"])
    mask = relay(data, a)
    polarized(data, mask, a)
    polarimeter(data["calibration"])
    if args.poppy:
        aberrated_pupil(data["aberrated"])
    if args.tmm:
        coated_surfaces(data["coatings"])
    if args.mitsuba:
        interfaces(data["interfaces"])
        rough_interfaces(data["rough"])
    print("All numerical comparisons passed.")


if __name__ == "__main__":
    main()
