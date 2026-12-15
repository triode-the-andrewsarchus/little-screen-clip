"""Build offline reference tables. Source versions and extraction steps are in science/SOURCES.md."""
import gzip
import json
from pathlib import Path
import re
import sqlite3
import sys

SOURCE = Path(sys.argv[1])
DEST = Path(__file__).resolve().parents[1] / 'crates/clip-workbench/src/tools/science/chemistry/data'
db = sqlite3.connect(SOURCE / 'mendeleev/elements.db')
ptable = json.loads(gzip.decompress((SOURCE / 'pymatgen/core/periodic_table.json.gz').read_bytes()))


def write(name, rows):
    with (DEST / f'{name}.tsv').open('w', encoding='utf8') as out:
        for row in rows:
            fields = ('' if item is None else str(item) for item in row)
            print('\t'.join(fields).rstrip('\t'), file=out)


def physical():
    for z, symbol, abundance, thermal, lattice, radius, configuration in db.execute(
        'select atomic_number, symbol, abundance_crust, thermal_conductivity, lattice_structure, '
        'metallic_radius_c12, electronic_configuration from elements order by atomic_number'
    ):
        rho = ptable.get(symbol, {}).get('Electrical resistivity')
        conductivity = f'{1/rho:.7g}' if rho else None
        yield z, abundance, thermal, conductivity, lattice, radius, configuration


def isotopes():
    for key, z, a, mass, abundance, length, unit, radio in db.execute(
        'select id, atomic_number, mass_number, mass, abundance, half_life, half_life_unit, '
        'is_radioactive from isotopes order by atomic_number, mass_number'
    ):
        lifetime = 'Stable' if abundance and not radio else 'Unknown'
        if length is not None:
            unit = unit.replace('sec', 's').replace('year', 'y').replace('minute', 'min')
            lifetime = f'{length:g} {unit}'
        modes = list(db.execute('select mode from isotopedecaymodes where isotope_id=? '
                                'and is_allowed_not_observed is not 1 order by intensity desc, id', (key,)))
        if modes and lifetime == 'Stable':
            lifetime = 'Unknown'
        yield z, a, mass, abundance, lifetime, ','.join(row[0] for row in modes)


def spectra():
    symbols = {symbol: z for z, symbol in db.execute('select atomic_number, symbol from elements')}
    for page in range(8, 15):
        for line in (SOURCE / f'list{page}.md').read_text().splitlines():
            match = re.match(r'\s*([\d.]*)[^|]*\|\s*([\d.]+)\s*\|\s*\[(\w+)\s+(I{0,2})\s*\]', line)
            if match:
                intensity, wavelength, symbol, stage = match.groups()
                if 3800 <= float(wavelength) <= 7500:
                    yield symbols[symbol], f'{float(wavelength)/10:.6f}'.rstrip('0').rstrip('.'), intensity, len(stage)


write('physical', physical())
write('isotopes', isotopes())
write('radii', db.execute('select atomic_number, charge, round(ionic_radius,2), coordination, spin '
                          'from ionicradii where ionic_radius > 0 order by atomic_number, charge, '
                          'coordination="VI" desc, spin="HS" desc, most_reliable desc, id'))
write('spectra', spectra())
