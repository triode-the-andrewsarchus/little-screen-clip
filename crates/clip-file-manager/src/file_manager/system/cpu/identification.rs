//! CPU-local identification in the disposable metadata helper, never via a device.
use super::super::{Document, model::Fact};
use raw_cpuid::{CpuId, CpuIdReader};
use std::{io, path::Path};

// Read only the advertised flags from the already captured CPUID leaves.
macro_rules! features {
    ($info:ident, $($flag:ident),+ $(,)?) => {{
        let flags = [$(($info.$flag(), stringify!($flag))),+];
        let names = flags.into_iter()
            .filter(|(present, _)| *present)
            .map(|(_, name)| name.trim_start_matches("has_").replace('_', " ").to_ascii_uppercase())
            .collect::<Vec<_>>();
        if names.is_empty() { "None reported".into() } else { names.join(", ") }
    }};
}

fn decoded<R: CpuIdReader>(reader: &CpuId<R>) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    if let Some(vendor) = reader.get_vendor_info() {
        fields.push(("CPU vendor", vendor.as_str().into()));
    }
    if let Some(brand) = reader.get_processor_brand_string() {
        fields.push(("CPU model", brand.as_str().into()));
    }
    if let Some(info) = reader.get_feature_info() {
        fields.push((
            "CPU family/model/stepping",
            format!(
                "{} / {} / {}",
                info.family_id(),
                info.model_id(),
                info.stepping_id()
            ),
        ));
        fields.push((
            "CPUID base capabilities",
            features!(
                info,
                has_acpi,
                has_aesni,
                has_apic,
                has_avx,
                has_clflush,
                has_cmov,
                has_cmpxchg16b,
                has_cmpxchg8b,
                has_cnxtid,
                has_cpl,
                has_dca,
                has_de,
                has_ds,
                has_ds_area,
                has_eist,
                has_f16c,
                has_fma,
                has_fpu,
                has_fxsave_fxstor,
                has_htt,
                has_hypervisor,
                has_mca,
                has_mce,
                has_mmx,
                has_monitor_mwait,
                has_movbe,
                has_msr,
                has_mtrr,
                has_oxsave,
                has_pae,
                has_pat,
                has_pbe,
                has_pcid,
                has_pclmulqdq,
                has_pdcm,
                has_pge,
                has_popcnt,
                has_pse,
                has_pse36,
                has_psn,
                has_rdrand,
                has_smx,
                has_ss,
                has_sse,
                has_sse2,
                has_sse3,
                has_sse41,
                has_sse42,
                has_ssse3,
                has_sysenter_sysexit,
                has_tm,
                has_tm2,
                has_tsc,
                has_tsc_deadline,
                has_vme,
                has_vmx,
                has_x2apic,
                has_xsave
            ),
        ));
    }
    if let Some(info) = reader.get_extended_feature_info() {
        fields.push((
            "CPUID structured capabilities",
            features!(
                info,
                has_adx,
                has_amx_bf16,
                has_amx_int8,
                has_amx_tile,
                has_avx10,
                has_avx2,
                has_avx512_4fmaps,
                has_avx512_4vnniw,
                has_avx512_bf16,
                has_avx512_fp16,
                has_avx512_ifma,
                has_avx512_vp2intersect,
                has_avx512bitalg,
                has_avx512bw,
                has_avx512cd,
                has_avx512dq,
                has_avx512er,
                has_avx512f,
                has_avx512pf,
                has_avx512vbmi,
                has_avx512vbmi2,
                has_avx512vl,
                has_avx512vnni,
                has_avx512vpopcntdq,
                has_avx_ifma,
                has_avx_ne_convert,
                has_avx_vnni,
                has_avx_vnni_int16,
                has_avx_vnni_int8,
                has_bmi1,
                has_bmi2,
                has_cet_ss,
                has_cet_sss,
                has_clflushopt,
                has_clwb,
                has_fdp,
                has_fpu_cs_ds_deprecated,
                has_fsgsbase,
                has_fsrcrs,
                has_fsrs,
                has_fzrm,
                has_gfni,
                has_hle,
                has_hreset,
                has_invd_disable_post_bios_done,
                has_invpcid,
                has_la57,
                has_lam,
                has_mpx,
                has_msrlist,
                has_ospke,
                has_pku,
                has_prefetchi,
                has_prefetchwt1,
                has_processor_trace,
                has_rdpid,
                has_rdseed,
                has_rdta,
                has_rdtm,
                has_rep_movsb_stosb,
                has_rtm,
                has_sgx,
                has_sgx_lc,
                has_sha,
                has_smap,
                has_smep,
                has_tme_en,
                has_tsc_adjust_msr,
                has_uiret_uif,
                has_umip,
                has_vaes,
                has_vpclmulqdq,
                has_waitpkg
            ),
        ));
    }
    if let Some(info) = reader.get_extended_processor_and_feature_identifiers() {
        fields.push((
            "CPUID extended capabilities",
            features!(
                info,
                has_1gib_pages,
                has_3dnow,
                has_64bit_mode,
                has_addr_mask_extension,
                has_alt_mov_cr8,
                has_amd_3dnow_extensions,
                has_cmp_legacy,
                has_data_access_bkpt_extension,
                has_execute_disable,
                has_ext_apic_space,
                has_fast_fxsave_fxstor,
                has_fma4,
                has_ibs,
                has_lahf_sahf,
                has_lwp,
                has_lzcnt,
                has_misaligned_sse_mode,
                has_mmx_extensions,
                has_monitorx_mwaitx,
                has_nb_perf_cntr_extensions,
                has_osvw,
                has_perf_cntr_extensions,
                has_perf_cntr_llc_extensions,
                has_perf_tsc,
                has_prefetchw,
                has_rdtscp,
                has_skinit,
                has_sse4a,
                has_svm,
                has_syscall_sysret,
                has_tbm,
                has_topology_extensions,
                has_wdt,
                has_xop
            ),
        ));
    }
    fields
}

struct Affinity {
    original: rustix::thread::CpuSet,
    restored: bool,
}
impl Affinity {
    fn restore(&mut self) -> io::Result<()> {
        rustix::thread::sched_setaffinity(None, &self.original)?;
        self.restored = true;
        Ok(())
    }
}
impl Drop for Affinity {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.restore();
        }
    }
}

fn pinned(id: u32) -> io::Result<Vec<(&'static str, String)>> {
    if id as usize >= rustix::thread::CpuSet::MAX_CPU {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "CPU exceeds bounded affinity-mask capacity",
        ));
    }
    // SAFETY: ARCH_GET_CPUID ignores addr and reports the current thread's flag.
    // Do not execute CPUID if the kernel cannot confirm it is enabled.
    if unsafe { libc::syscall(libc::SYS_arch_prctl, 0x1011, 0) } != 1 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "CPUID execution is disabled or unverified",
        ));
    }
    let original = rustix::thread::sched_getaffinity(None)?;
    let mut guard = Affinity {
        original,
        restored: false,
    };
    let mut selected = rustix::thread::CpuSet::new();
    selected.set(id as usize);
    rustix::thread::sched_setaffinity(None, &selected)?;
    if rustix::thread::sched_getcpu() != id as usize {
        return Err(io::Error::other("CPU placement could not be verified"));
    }
    let result = decoded(&CpuId::new());
    if rustix::thread::sched_getcpu() != id as usize {
        return Err(io::Error::other("CPU changed during CPUID observation"));
    }
    guard.restore()?;
    Ok(result)
}

pub(super) fn collect(document: &mut Document, cpu: &Path, id: u32) {
    use little_clip_core::kernel_interface::{self, Filesystem, Kind};
    // Ordinary synthetic fixtures and non-sysfs lookalikes must not probe hardware.
    if !kernel_interface::classify(cpu).is_ok_and(|kind| {
        kind == Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        }
    }) {
        return;
    }
    match pinned(id) {
        Ok(fields) => {
            for (label, value) in fields {
                let mut fact = Fact::text(label, value, cpu.into());
                fact.origin = format!("CPUID instruction on pinned logical CPU {id}");
                document.facts.push(fact);
            }
            document.facts.push(Fact::text("CPU feature interpretation",
                "Advertised CPUID capabilities; enabled OS state and usable instructions can differ. Topology/cache sharing remains kernel-reported. No CPUID or MSR device was opened.", cpu.into()));
        }
        Err(error) => document
            .facts
            .push(Fact::failure("CPU identification", cpu.into(), error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raw_cpuid::CpuIdResult;
    #[test]
    fn synthetic_cpuid_reports_vendor_model_and_advertised_capabilities() {
        let reader = CpuId::with_cpuid_reader(|leaf, _| {
            let mut result = CpuIdResult {
                eax: 0,
                ebx: 0,
                ecx: 0,
                edx: 0,
            };
            match leaf {
                0 => {
                    result.eax = 7;
                    result.ebx = u32::from_le_bytes(*b"Genu");
                    result.edx = u32::from_le_bytes(*b"ineI");
                    result.ecx = u32::from_le_bytes(*b"ntel");
                }
                1 => {
                    result.eax = 0x306a9;
                    result.edx = 1 << 26;
                }
                7 => result.ebx = 1 << 5,
                0x80000000 => result.eax = 0x80000004,
                0x80000002 => {
                    result.eax = u32::from_le_bytes(*b"Test");
                    result.ebx = u32::from_le_bytes(*b" CPU");
                }
                _ => {}
            }
            result
        });
        let fields = decoded(&reader);
        assert!(fields.contains(&("CPU vendor", "GenuineIntel".into())));
        assert!(fields.contains(&("CPU model", "Test CPU".into())));
        assert!(fields.iter().any(|(_, value)| value.contains("SSE2")));
        assert!(fields.iter().any(|(_, value)| value.contains("AVX2")));
    }
    #[test]
    fn unsupported_leaves_and_excessive_cpu_ids_have_explicit_fallbacks() {
        let reader = CpuId::with_cpuid_reader(|_, _| CpuIdResult {
            eax: 0,
            ebx: 0,
            ecx: 0,
            edx: 0,
        });
        assert!(
            !decoded(&reader)
                .iter()
                .any(|(label, _)| *label == "CPU model")
        );
        assert_eq!(
            pinned(u32::MAX).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
