use super::{super::Visual, *};
use std::io::{Seek, Write};

fn inspect(ext: &str, data: &[u8]) -> Result<Report, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(data).unwrap();
    file.rewind().unwrap();
    read(&file, ext, &AtomicBool::new(false)).map(|i| i.report)
}

fn parent(report: &Report, name: &str) -> String {
    let Visual::Graph(graph) = &report.visual else {
        panic!("Missing VM diagram")
    };
    let child = report.rows.iter().position(|r| r.name == name).unwrap();
    let parent = graph.nodes[child].parent.unwrap();
    assert!(graph.edges.contains(&(parent, child)));
    assert_eq!(graph.nodes[parent].sheet, graph.nodes[child].sheet);
    report.rows[parent].name.clone()
}

#[test]
fn current_vbox_excludes_snapshot_hardware_and_inactive_modes() {
    let xml =
        br#"<VirtualBox xmlns="http://www.virtualbox.org/"><Machine name="Survey" OSType="Linux">
      <MediaRegistry><HardDisks><HardDisk uuid="a" location="base.vdi">
        <HardDisk uuid="b" location="Snapshots/delta.vdi" format="VDI"/>
      </HardDisk></HardDisks></MediaRegistry>
      <Snapshot><Hardware><CPU count="8"/></Hardware>
        <StorageControllers><StorageController name="Obsolete"/></StorageControllers>
      </Snapshot>
      <Hardware><CPU count="2"/><Memory RAMSize="4096"/>
        <Network><Adapter slot="0" enabled="true"><DisabledModes><NAT/></DisabledModes>
          <BridgedInterface name="en0"/></Adapter></Network>
        <StorageControllers><StorageController name="SATA">
          <AttachedDevice type="HardDisk" port="1"><Image uuid="b"/></AttachedDevice>
        </StorageController></StorageControllers>
      </Hardware>
    </Machine></VirtualBox>"#;
    let report = inspect("vbox", xml).unwrap();
    assert!(report.summary.contains("2 vCPU · 4096 MiB RAM"));
    assert_eq!(parent(&report, "delta.vdi"), "SATA");
    assert_eq!(parent(&report, "Snapshots/delta.vdi"), "base.vdi");
    assert_eq!(parent(&report, "en0"), "NIC 0");
    assert!(
        !report
            .rows
            .iter()
            .any(|r| matches!(r.name.as_str(), "NAT" | "8 vCPU" | "Obsolete"))
    );
}

const OVF: &[u8] = br#"<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1"
 xmlns:o="http://schemas.dmtf.org/ovf/envelope/1" xmlns:r="urn:rasd">
  <References><File o:id="file1" o:href="Data%20disk.vmdk" o:size="4"/></References>
  <DiskSection><Disk o:diskId="d1" o:fileRef="file1" o:capacity="8" o:capacityAllocationUnits="byte * 2^30"/></DiskSection>
  <NetworkSection><Network o:name="Lab"/></NetworkSection>
  <VirtualSystem o:id="VM"><VirtualHardwareSection>
    <StorageItem><r:ResourceType>17</r:ResourceType><r:Parent>4</r:Parent><r:HostResource>ovf:/disk/d1</r:HostResource></StorageItem>
    <Item><r:ResourceType>6</r:ResourceType><r:InstanceID>4</r:InstanceID></Item>
    <Item><r:ResourceType>4</r:ResourceType><r:VirtualQuantity>1024</r:VirtualQuantity><r:AllocationUnits>MegaBytes</r:AllocationUnits></Item>
    <EthernetPortItem><r:ResourceType>10</r:ResourceType><r:Connection>Lab</r:Connection></EthernetPortItem>
  </VirtualHardwareSection></VirtualSystem>
</Envelope>"#;

#[test]
fn ovf_resolves_out_of_order_controllers_units_and_networks() {
    let report = inspect("ovf", OVF).unwrap();
    assert_eq!(parent(&report, "Disk · 8.0 GiB"), "SCSI controller");
    assert_eq!(parent(&report, "Lab"), "Network adapter");
    assert_eq!(parent(&report, "d1"), "Data%20disk.vmdk");
    assert!(report.summary.contains("1.0 GiB RAM"));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.value == "Disk" && r.detail.contains("External reference"))
    );
}

#[test]
fn legacy_collections_use_per_vm_ids_and_disclose_no_product_values() {
    let xml = br#"<Envelope xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
    <Content xsi:type="ovf:VirtualSystemCollection_Type">
      <Content xsi:type="ovf:VirtualSystem_Type" id="old">
        <Section xsi:type="ovf:ProductSection_Type"><Property value="secret"/></Section>
        <Section xsi:type="ovf:VirtualHardwareSection_Type">
          <Item><InstanceId>5</InstanceId><ResourceType>5</ResourceType></Item>
        </Section>
      </Content>
      <Content xsi:type="ovf:VirtualSystem_Type" id="new">
        <Section xsi:type="ovf:VirtualHardwareSection_Type">
          <Item><InstanceId>5</InstanceId><ResourceType>6</ResourceType></Item>
          <Item><Parent>5</Parent><ResourceType>17</ResourceType></Item>
        </Section>
      </Content>
    </Content></Envelope>"#;
    let report = inspect("ovf", xml).unwrap();
    assert_eq!(report.summary, "2 virtual machines");
    assert_eq!(parent(&report, "Disk"), "SCSI controller");
    assert!(report.rows.iter().all(|r| !r.detail.contains("secret")));
}

fn ova(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for &(name, data) in members {
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        tar.append_data(&mut header, name, data).unwrap();
    }
    tar.into_inner().unwrap()
}

#[test]
fn ova_joins_only_archive_names_and_reports_mismatches() {
    for (data, status) in [(b"data".as_slice(), "In package"), (b"x", "Size mismatch")] {
        let bytes = ova(&[("Lab/VM.OVF", OVF), ("Lab/Data disk.vmdk", data)]);
        let report = inspect("ova", &bytes).unwrap();
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.value == "Disk" && r.detail.contains(status))
        );
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Lab/Data disk.vmdk" && r.value == "Package member")
        );
    }
    let bytes = ova(&[("Lab/VM.ovf", OVF), ("Data disk.vmdk", b"data")]);
    assert!(
        inspect("ova", &bytes)
            .unwrap()
            .rows
            .iter()
            .any(|r| r.detail.contains("Not in package"))
    );
}

#[test]
fn archive_seeks_over_disk_bytes_larger_than_the_metadata_budget() {
    let mut file = tempfile::tempfile().unwrap();
    let mut disk = tar::Header::new_ustar();
    disk.set_path("Data disk.vmdk").unwrap();
    disk.set_size(32 << 20);
    disk.set_mode(0o644);
    disk.set_cksum();
    file.write_all(disk.as_bytes()).unwrap();
    // A sparse file keeps this fixture small. A streaming tar scan would
    // hit the metadata limit before reaching the OVF.
    file.seek(std::io::SeekFrom::Start(512 + (32 << 20)))
        .unwrap();
    file.write_all(&ova(&[("Lab.ovf", OVF)])).unwrap();
    file.rewind().unwrap();
    let report = read(&file, "ova", &AtomicBool::new(false)).unwrap().report;
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.value == "Disk" && r.detail.contains("Size mismatch"))
    );
}

#[test]
fn empty_collections_and_alternative_profiles_do_not_imply_running_hardware() {
    let empty = inspect(
        "ovf",
        br#"<Envelope><VirtualSystemCollection id="lab"/></Envelope>"#,
    )
    .unwrap();
    assert_eq!(empty.summary, "0 virtual machines");
    assert_eq!(empty.rows[0].name, "lab");
    let xml=br#"<Envelope><DeploymentOptionSection>
        <Configuration id="small"/><Configuration id="large" default="true"/>
      </DeploymentOptionSection><VirtualSystem id="lab"><VirtualHardwareSection>
        <Item configuration="small"><ResourceType>3</ResourceType><VirtualQuantity>2</VirtualQuantity></Item>
        <Item configuration="large"><ResourceType>3</ResourceType><VirtualQuantity>8</VirtualQuantity></Item>
      </VirtualHardwareSection></VirtualSystem></Envelope>"#;
    let report = inspect("ovf", xml).unwrap();
    assert_eq!(report.summary, "lab · 2 configurations");
    assert_eq!(parent(&report, "large · 8 vCPU"), "lab");
}

#[test]
fn rejects_truncation_duplicate_descriptors_links_entities_and_cancellation() {
    let mut short = ova(&[("Lab.ovf", OVF)]);
    short.truncate(512 + OVF.len() - 1);
    assert!(inspect("ova", &short).is_err());
    assert!(inspect("ova", &ova(&[("x.ovf", OVF), ("y.ovf", OVF)])).is_err());
    let mut tar = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_ustar();
    header.set_size(0);
    header.set_entry_type(tar::EntryType::Symlink);
    tar.append_link(&mut header, "link.ovf", "target.ovf")
        .unwrap();
    let err = inspect("ova", &tar.into_inner().unwrap()).err().unwrap();
    assert!(err.contains("link"));
    let dtd = br#"<!DOCTYPE Envelope [<!ENTITY name SYSTEM "file:///dev/null">]><Envelope><VirtualSystem><Name>&name;</Name></VirtualSystem></Envelope>"#;
    assert!(inspect("ovf", dtd).is_err());
    let file = tempfile::tempfile().unwrap();
    assert!(
        read(&file, "ova", &AtomicBool::new(true))
            .err()
            .unwrap()
            .contains("cancelled")
    );
}

#[test]
fn saved_snapshot_hardware_does_not_inflate_sort_keys() {
    use std::io::{Seek, Write};
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(br#"<VirtualBox><Machine name="Atlas" OSType="Linux"><Snapshot><Hardware><CPU count="64"/></Hardware></Snapshot><Hardware><CPU count="4"/><Memory RAMSize="8192"/></Hardware></Machine></VirtualBox>"#).unwrap();
    file.rewind().unwrap();
    let info = super::machine(&file, "vbox", &false.into()).unwrap();
    assert_eq!((info.cpus, info.ram), (Some(4), Some(8 << 30)));
    assert_eq!(info.guest, "Linux");
}
