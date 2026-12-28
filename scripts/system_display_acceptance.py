#!/usr/bin/env python3
"""Read-only PCI/display preview acceptance using the private Weston/Niri runner."""
from pathlib import Path
import json
import subprocess
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def render_sibling(relations, gpu):
    """Use only the renderer registered beside the selected card."""
    for relation in relations:
        if relation['label'] != 'Related DRM interface':
            continue
        sibling = Path(relation['target'])
        if (sibling.parent == gpu / 'drm' and sibling.name.startswith('renderD')
                and sibling.name.removeprefix('renderD').isdigit()):
            return sibling
    return None


def fixtures(root, binary):
    for connector in sorted(Path('/sys/class/drm').iterdir()):
        if '-' not in connector.name or not (connector / 'edid').is_file():
            continue
        observation = root / '.display-observation.json'
        subprocess.run([str(binary.resolve()), '--internal-system-inspector', str(connector), str(observation)], check=True, timeout=3)
        document = json.loads(observation.read_bytes())
        if not any(fact['label'] == 'Monitor name' for fact in document['facts']):
            continue
        if not any(fact['label'].endswith('Connection status') and fact['value'] == 'connected'
                   for fact in document['facts']):
            continue
        card = Path('/sys/class/drm') / connector.name.split('-', 1)[0]
        gpu = (card / 'device').resolve()
        (root / 'a-pci').symlink_to(gpu, target_is_directory=True)
        (root / 'b-display').symlink_to(connector, target_is_directory=True)
        (root / 'c-card').symlink_to(card, target_is_directory=True)
        if sibling := render_sibling(document['relations'], gpu):
            (root / 'd-render').symlink_to(sibling, target_is_directory=True)
        (root / 'notes.txt').write_text('Ordinary file beside read-only hardware observations.\n')
        return
    raise RuntimeError('No local connector with an observed monitor name; use synthetic EDID tests on headless systems')


def exercise(session, root):
    session.observe('01-display-strips', ['a-pci', 'b-display', 'Encoder'])
    session.hide_shelf()
    session.observe('02-mixed-folder', ['a-pci', 'b-display', 'notes.txt'])
    session.open_preview_strip('02-mixed-folder', 'a-pci')
    session.observe('03-pci-inspector', ['PCI vendor', 'PCI device', 'Address fields'])
    session.click(*session.word('03-pci-inspector', 'Address', tree=True, minimum_y=220))
    session.observe('03b-pci-address-components', ['Domain', 'Bus', 'Device', 'Function'])
    session.click(*session.word('03b-pci-address-components', 'Domain', tree=True, minimum_y=220))
    session.observe('03c-domain-source', ['PCI domain', 'Clear'])
    session.key('Escape')
    session.key('Escape')
    session.observe('04-folder-return', ['a-pci', 'b-display'])
    session.open_preview_strip('04-folder-return', 'b-display')
    document = json.loads((root / '.display-observation.json').read_bytes())
    raw = next((f['value'] for f in document['facts'] if f['label'].endswith('Advertised mode names')), None)
    modes = [line.strip() for line in (raw or '').splitlines() if line.strip()]
    expected = ['Connection status', 'Encoder association', 'EDID details']
    if modes:
        expected.extend(['Advertised mode names', 'View raw list', f'{len(set(modes))} distinct'])
    session.observe('05-connector-inspector', expected)
    if modes:
        session.click(*session.word('05-connector-inspector', 'raw', minimum_y=250))
        session.observe('05a-raw-modes', ['Advertised mode names', modes[0]])
        session.key('Escape')
        session.observe('05b-monitor-return', expected)
    session.filter_inspector('edid')
    session.observe('06-monitor-metadata', ['EDID', 'Monitor name'])
    session.key('Escape')
    session.key('Escape')
    session.observe('07-final-folder', ['a-pci', 'b-display', 'notes.txt'])
    session.scroll_to_visible('08-card-row', ['c-card'], step=150, attempts=5)
    session.open_preview_strip('08-card-row', 'c-card')
    session.observe('09-card-inspector', [
        'DRM primary access node', 'Display connections', 'Encoder',
    ], expected_any=('ports observed', 'port observed'))
    session.filter_inspector('sibling inventory')
    session.observe('10-card-sibling-inventory', ['DRM sibling inventory', 'observed sibling', '32 retained'])
    session.key('Escape')
    session.key('Escape')
    session.observe('11-card-folder-return', ['a-pci', 'b-display', 'c-card'])
    if (root / 'd-render').is_symlink():
        session.scroll_to_visible('12-render-row', ['d-render', 'GPU rendering', 'Primary card'], step=150, attempts=5)
        session.open_preview_strip('12-render-row', 'd-render')
        session.observe('13-render-inspector', [
            'DRM render access node', 'without display control', 'Primary card', 'Display connections',
        ])
        session.click(*session.word('13-render-inspector', 'Primary', tree=True, minimum_y=260))
        session.observe('13a-primary-link', ['DRM primary access node', 'Display connections'])
        session.click(*session.word('13a-primary-link', 'Back', minimum_y=90))
        session.observe('13b-render-back', ['DRM render access node', 'without display control'])
        session.key('Escape')
        session.observe('14-render-return', ['d-render', 'notes.txt'])


def main():
    args = application_arguments(__doc__, Path('target/release/clip-file-manager'))
    output, root = media_fixture_directory(args)
    fixtures(root, args.binary)
    return run_application_acceptance(args, output, root, exercise, 'PCI and display metadata')


if __name__ == '__main__':
    raise SystemExit(main())
