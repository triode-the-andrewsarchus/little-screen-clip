"""Reproducible, nonbootable VM settings and package for Files."""
from io import BytesIO
import tarfile

from doc_disk_samples import atlas_volume


def appliance_examples(sample):
    sample('vbox', 'Survey.vbox').write_bytes(b"""<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.18-linux">
  <Machine uuid="{08377c45-125b-4b59-ad32-faee8b522129}" name="Survey" OSType="Debian_64">
    <MediaRegistry><HardDisks>
      <HardDisk uuid="{0c3933eb-3050-43ed-8274-e7d4dad8940b}" location="Survey.vdi" format="VDI"/>
    </HardDisks></MediaRegistry>
    <Hardware>
      <CPU count="4"/>
      <Memory RAMSize="8192"/>
      <Display controller="VMSVGA" VRAMSize="128"/>
      <Network>
        <Adapter slot="0" enabled="true" type="82540EM" cable="true">
          <InternalNetwork name="Soundings"/>
        </Adapter>
      </Network>
    </Hardware>
    <StorageControllers>
      <StorageController name="SATA" type="AHCI" PortCount="2">
        <AttachedDevice type="HardDisk" port="0" device="0">
          <Image uuid="{0c3933eb-3050-43ed-8274-e7d4dad8940b}"/>
        </AttachedDevice>
        <AttachedDevice type="DVD" port="1" device="0"/>
      </StorageController>
    </StorageControllers>
  </Machine>
</VirtualBox>""")
    data = bytes(atlas_volume())
    xml = f"""<?xml version="1.0"?>
<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1"
 xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1"
 xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData">
  <References><File ovf:id="map" ovf:href="Atlas.img" ovf:size="{len(data)}"/></References>
  <DiskSection>
    <Info>Data drives</Info>
    <Disk ovf:diskId="atlas" ovf:capacity="{len(data)}" ovf:fileRef="map" ovf:format="urn:example:raw"/>
    <Disk ovf:diskId="scratch" ovf:capacity="24" ovf:capacityAllocationUnits="byte * 2^30"/>
  </DiskSection>
  <NetworkSection>
    <Info>Survey network</Info>
    <Network ovf:name="Soundings"><Description>Local telemetry</Description></Network>
  </NetworkSection>
  <VirtualSystem ovf:id="chartroom">
    <Info>Chart service</Info>
    <Name>Chart room</Name>
    <VirtualHardwareSection>
      <Info>Declared resources</Info>
      <Item><rasd:ElementName>Processor</rasd:ElementName><rasd:InstanceID>1</rasd:InstanceID>
        <rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>2</rasd:VirtualQuantity></Item>
      <Item><rasd:AllocationUnits>byte * 2^20</rasd:AllocationUnits><rasd:ElementName>RAM</rasd:ElementName>
        <rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType>
        <rasd:VirtualQuantity>4096</rasd:VirtualQuantity></Item>
      <Item><rasd:ElementName>SCSI</rasd:ElementName><rasd:InstanceID>3</rasd:InstanceID>
        <rasd:ResourceType>6</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:ElementName>Atlas</rasd:ElementName>
        <rasd:HostResource>ovf:/disk/atlas</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID>
        <rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>1</rasd:AddressOnParent><rasd:ElementName>Scratch</rasd:ElementName>
        <rasd:HostResource>ovf:/disk/scratch</rasd:HostResource><rasd:InstanceID>5</rasd:InstanceID>
        <rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      <Item><rasd:Connection>Soundings</rasd:Connection><rasd:ElementName>Ethernet</rasd:ElementName>
        <rasd:InstanceID>6</rasd:InstanceID><rasd:ResourceSubType>VMXNET3</rasd:ResourceSubType>
        <rasd:ResourceType>10</rasd:ResourceType></Item>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>""".encode()
    sample('ovf', 'Chart-room.ovf').write_bytes(xml)
    output = BytesIO()
    with tarfile.open(fileobj=output, mode='w', format=tarfile.USTAR_FORMAT) as archive:
        for name, content in [('Chart-room.ovf', xml), ('Atlas.img', data)]:
            member = tarfile.TarInfo(name)
            member.size = len(content)
            archive.addfile(member, BytesIO(content))
    sample('ova', 'Chart-room.ova').write_bytes(output.getvalue())
