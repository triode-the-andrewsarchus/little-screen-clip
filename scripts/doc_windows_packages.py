"""Small deterministic, data-only Windows packages for the Files guide."""

from io import BytesIO
from struct import pack
from zipfile import ZipFile, ZipInfo
import zlib


def windows_package(ext, logo):
    desktop = ext == "msix"
    title = "Atlas Tide Log" if desktop else "Atlas Pocket Guide"
    namespace = ("manifest/foundation/windows10" if desktop else "2010/manifest")
    family = ('<TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" '
              'MaxVersionTested="10.0.22621.0"/>' if desktop else "")
    manifest = f'''<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/{namespace}"
 xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities">
  <Identity Name="Atlas.{ext.upper()}" Version="2.4.1.0" ProcessorArchitecture="x64" Publisher="CN=Atlas"/>
  <Properties>
    <DisplayName>{title}</DisplayName>
    <PublisherDisplayName>Atlas Field Notes</PublisherDisplayName>
    <Description>Offline harbor observations and tide readings</Description>
    <Logo>Assets\\Tides.png</Logo>
  </Properties>
  <Dependencies>
    {family}
    <PackageDependency Name="Atlas.Charts" MinVersion="1.2.0.0" Publisher="CN=Atlas"/>
  </Dependencies>
  <Resources><Resource Language="en-US"/></Resources>
  <Applications><Application Id="Guide" StartPage="Guide/index.html"/></Applications>
  <Capabilities>
    <Capability Name="internetClient"/>
    <DeviceCapability Name="location"/>
    {'<rescap:Capability Name="runFullTrust"/>' if desktop else ''}
  </Capabilities>
</Package>'''
    data = BytesIO()
    with ZipFile(data, "w") as package:
        package.writestr(ZipInfo("AppxManifest.xml"), manifest)
        package.writestr(ZipInfo("Assets/Tides.scale-200.png"), logo)
        package.writestr(ZipInfo("Guide/index.html"), f"<h1>{title}</h1>")
        package.writestr(ZipInfo("Guide/harbor.csv"), TIDES)
    return data.getvalue()


TIDES = "hour,height_m\n" + "".join(f"{h},{0.8 + abs(h % 12 - 6) * 0.2:.1f}\n" for h in range(24))


def cabinet_sample():
    """A single MSZIP block with three files, including a shared subdirectory."""
    files = {
        b"Guide\\Harbor.csv": TIDES.encode(),
        b"Guide\\Legend.txt": b"Height in metres above chart datum.\n",
        b"Readme.txt": b"Atlas harbor observations, June 14\n",
    }
    entries = bytearray()
    payload = bytearray()
    for name, content in files.items():
        entries.extend(pack("<IIHHHH", len(content), len(payload), 0, 0x58ce, 0, 0x20))
        entries.extend(name + b"\0")
        payload.extend(content)
    compressed = b"CK" + zlib.compress(payload)[2:-4]  # Raw DEFLATE without zlib framing.
    data = pack("<IHH", 0, len(compressed), len(payload)) + compressed
    start = 36 + 8 + len(entries)
    header = pack("<4s4xI4xI4xBBHHHHH", b"MSCF", start + len(data), 44, 3, 1, 1, len(files), 0, 12, 0)
    folder = pack("<IHH", start, 1, 1)
    return header + folder + entries + data


def windows_examples(sample):
    from doc_office_samples import chart

    for ext, name, values in (("msix", "Atlas Tide Log.msix", [17, 30, 42, 30, 17]),
                              ("appx", "Atlas Pocket Guide.appx", [40, 19, 13, 19, 40])):
        sample(ext, name).write_bytes(windows_package(ext, chart(144, 144, values)))
    sample("cab", "Harbor observations.cab").write_bytes(cabinet_sample())
