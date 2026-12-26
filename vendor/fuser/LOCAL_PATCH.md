This is fuser 0.18.0, licensed under MIT (see LICENSE.md).

The Linux direct mount path in `src/mnt/fuse_pure.rs` now passes
`fuse.<subtype>` to mount(2) when Subtype is configured, matching fusermount.
Upstream always passes `fuse` here and uses Subtype only as a fallback source
name. Catalog recognition requires both its subtype and UUID-qualified source;
losing the subtype also bypasses metadata-only directory listing.

The existing real-FUSE catalog integration test reproduces the failure in an
owned root VM. It checks mount identity, exclusion labels and zero payload
opens during metadata inventory. Private desktop redaction exercises the
packaged helper through the same path. Keep sole-owner teardown; AutoUnmount
is not a substitute for preserving the configured filesystem type.
