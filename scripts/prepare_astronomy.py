"""Private worker for the desktop downloader. Run in an empty staging directory."""

import importlib.util
import os
import shutil
import subprocess
import sys
from pathlib import Path


def dependencies(task):
    packages = {
        "orbits": [],
        "passes": [],
        "shapes": ["spiceypy"],
        "spacecraft": ["numpy", "Pillow", "trimesh>=4.12", "DracoPy>=2.2"],
        "moon": ["Pillow"],
        "periodic": [],
        "exoplanets": [],
        "pulsars": [],
        "profiles": ["numpy", "astropy"],
        "band": ["numpy", "scipy", "OpenImageIO"],
        "clusters": ["numpy", "scipy", "Pillow"],
        "nebulae": ["numpy", "scipy", "Pillow"],
        "web": ["numpy", "scipy", "Pillow"],
        "medium": ["numpy", "scipy", "Pillow"],
        "structure": ["numpy", "scipy", "Pillow"],
        "neighborhood": ["numpy", "scipy", "Pillow"],
        "dust": ["numpy", "scipy", "Pillow", "astropy-healpix"],
    }[task]
    if task != "moon" and packages and not shutil.which("zstd") and sys.version_info < (3, 14):
        packages.append("zstandard")
    modules = {"Pillow": "PIL", "astropy-healpix": "astropy_healpix"}
    # Versioned requirements need the resolver even if an older module is present.
    if all(">=" not in p and importlib.util.find_spec(modules.get(p, p)) for p in packages):
        return
    # Don't modify the desktop's environment. Resolve the complete stack together
    # to avoid mixing wheels with incompatible system versions of numpy.
    target = Path.cwd() / "wheels"
    print("Preparing temporary Python dependencies", flush=True)
    if shutil.which("uv") and not importlib.util.find_spec("pip"):
        installer = [
            "uv",
            "--no-config",
            "--no-cache",
            "pip",
            "install",
            "--python",
            sys.executable,
        ]
    elif importlib.util.find_spec("pip"):
        installer = [
            sys.executable,
            "-I",
            "-m",
            "pip",
            "--isolated",
            "install",
            "--no-compile",
            "--no-input",
            "--no-cache-dir",
            "--disable-pip-version-check",
        ]
    else:
        raise RuntimeError(
            "Install uv or pip for Python 3, or install " + ", ".join(packages)
        )
    subprocess.run(
        [*installer, "--only-binary=:all:", "--target", str(target), *packages],
        check=True,
    )
    sys.path.insert(0, str(target))


def prepare(task):
    dependencies(task)
    if task == "moon":
        import json
        import prepare_moon_maps

        prepare_moon_maps.prepare(json.loads(Path("map.json").read_text()))
        return

    import prepare_solar_catalogs as solar

    sky, deep, cosmos, small = map(
        Path, ("sky-v1", "deep-sky-v1", "cosmos-v1", solar.SUBDIR)
    )
    for folder in (sky, deep, cosmos, small):
        folder.mkdir(exist_ok=True)
    if task == "orbits":
        solar.orbit_catalogs(small)
    elif task == "passes":
        solar.flyby_assets(small)
        solar.rosetta_spacecraft(small)
    elif task == "shapes":
        solar.shape_assets(small)
    elif task in ("exoplanets", "pulsars"):
        import prepare_stellar

        prepare_stellar.prepare(task, sky)
    elif task == "periodic":
        import prepare_star_profiles

        prepare_star_profiles.light_curves(sky)
    elif task == "profiles":
        import prepare_star_profiles

        prepare_star_profiles.prepare(sky)
    elif task in ("band", "medium", "spacecraft"):
        module, target = {
            "band": ("prepare_milky_way", sky),
            "medium": ("prepare_medium", cosmos),
            "spacecraft": ("prepare_spacecraft", Path("missions-v1")),
        }[task]
        target.mkdir(exist_ok=True)
        importlib.import_module(module).prepare(target)
    elif task == "structure":
        import prepare_galactic

        prepare_galactic.structure(cosmos)
        prepare_galactic.extended(cosmos)
    elif task in ("clusters", "nebulae"):
        import prepare_deep_sky

        getattr(prepare_deep_sky, task)(deep)
    else:
        import prepare_cosmos

        if task == "web":
            prepare_cosmos.cosmic_web(cosmos)
        elif task == "dust":
            prepare_cosmos.dust(
                cosmos, lambda value: Path("progress").write_text(str(value))
            )
        else:
            for build in [
                prepare_cosmos.group,
                prepare_cosmos.probes,
                prepare_cosmos.nearby,
                prepare_cosmos.density,
            ]:
                build(cosmos)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    for name in ("TMPDIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "UV_CACHE_DIR"):
        os.environ[name] = str(Path.cwd())
    os.environ["OPENBLAS_NUM_THREADS"] = "2"
    prepare(sys.argv[1])
