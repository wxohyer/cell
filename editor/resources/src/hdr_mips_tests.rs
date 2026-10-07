//! Real shared-resource preparation and cache accounting; no GPU or author-session claims.
use super::*;
use std::collections::BTreeSet;

fn version(number: u8) -> ResourceVersion {
    let mut asset = [0; 16];
    asset[15] = number;
    let mut revision = [0; 16];
    revision[14] = 1;
    revision[15] = number;
    ResourceVersion {
        asset: db::AssetId::from_bytes(asset).unwrap(),
        revision: db::AssetRevisionId::from_bytes(revision).unwrap(),
    }
}

fn texture(format: PixelFormat, width: u32, bytes: &[u8]) -> Arc<TextureAsset> {
    Arc::new(TextureAsset {
        format,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        }],
        mips: vec![TextureMip {
            width,
            height: 1,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: bytes.len() as u64,
            }],
        }],
    })
}

async fn prepare(
    cache: &Arc<ResourceCache>,
    textures: &BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    blocks: &BTreeMap<BlobId, Arc<[u8]>>,
) -> Result<PreparedResources, ProjectSessionPortError> {
    PreparedResources::prepare(
        Some(cache.clone()),
        &BTreeMap::new(),
        textures,
        &textures.keys().copied().collect::<BTreeSet<_>>(),
        blocks,
        &OperationContext::default(),
    )
    .await
}

#[test]
fn hdr_prepared_snapshots_share_one_sealed_mip_and_escaped_child_keeps_cache_charged() {
    pollster::block_on(async {
        let bytes: Arc<[u8]> = Arc::from(
            [0x8000u16, 0x0001, 0x7bff, 0xbc00]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let texture = texture(PixelFormat::Rgba16Float, 1, &bytes);
        let cache = Arc::new(ResourceCache::default());
        let blocks = BTreeMap::from([(BlobId::for_bytes(&bytes), bytes.clone())]);
        let textures =
            BTreeMap::from([(version(1), texture.clone()), (version(2), texture.clone())]);
        let first = prepare(&cache, &textures, &blocks).await.unwrap();
        let a = first.mips(version(1), &texture).unwrap();
        let b = first.mips(version(2), &texture).unwrap();
        assert!(
            Arc::ptr_eq(&a, &b),
            "exact descriptors share across asset versions"
        );
        let second = prepare(&cache, &textures, &blocks).await.unwrap();
        let c = second.mips(version(1), &texture).unwrap();
        assert!(Arc::ptr_eq(&a, &c));
        assert!(Arc::ptr_eq(&a[0], &c[0]));
        assert_eq!(a[0].format(), PixelFormat::Rgba16Float);
        assert_eq!(a[0].bytes(), bytes.as_ref());
        assert_eq!(a[0].rgba8_bytes(), None);
        let retained = a.retained_bytes();
        let stats = cache.stats();
        assert_eq!(stats.preparations, 1);
        assert_eq!(stats.cache_hits, 3);
        assert_eq!(
            (stats.entries, stats.raw_bytes, stats.decoded_bytes),
            (1, 0, retained)
        );
        assert_eq!(stats.total_bytes, retained);
        let child = a[0].clone();
        drop((a, b, c, first, second));
        cache.clear_unused();
        assert_eq!(cache.stats().decoded_bytes, retained);
        assert_eq!(child.bytes(), bytes.as_ref());
        drop(child);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
        assert_eq!(cache.stats().entries, 0);
    });
}

#[test]
fn rgba8_and_hdr_same_blob_have_distinct_cache_fingerprints_and_actual_header_charges() {
    pollster::block_on(async {
        // The same eight bytes are two RGBA8 pixels or one RGBA16F pixel.
        let bytes: Arc<[u8]> = Arc::from([0x00, 0x3c, 0x00, 0x40, 0x00, 0x42, 0x00, 0x3c]);
        let hdr = texture(PixelFormat::Rgba16Float, 1, &bytes);
        let rgba8 = texture(PixelFormat::Rgba8Unorm, 2, &bytes);
        assert_eq!(hdr.blocks[0].blob, rgba8.blocks[0].blob);
        assert_ne!(
            hdr.mip_fingerprint().unwrap(),
            rgba8.mip_fingerprint().unwrap()
        );
        let cache = Arc::new(ResourceCache::default());
        let textures = BTreeMap::from([(version(1), hdr.clone()), (version(2), rgba8.clone())]);
        let blocks = BTreeMap::from([(BlobId::for_bytes(&bytes), bytes.clone())]);
        let resources = prepare(&cache, &textures, &blocks).await.unwrap();
        let h = resources.mips(version(1), &hdr).unwrap();
        let r = resources.mips(version(2), &rgba8).unwrap();
        assert!(!Arc::ptr_eq(&h, &r));
        assert!(resources.mips(version(1), &rgba8).is_none());
        assert!(resources.mips(version(2), &hdr).is_none());
        assert_eq!(r[0].rgba8_bytes(), Some(bytes.as_ref()));
        assert_eq!(h[0].rgba8_bytes(), None);
        let header = std::mem::size_of::<DecodedTextureMip>() as u64;
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            header, 40,
            "typed payload tag must be charged, including RGBA8"
        );
        for proof in [&h, &r] {
            assert_eq!(
                proof.retained_bytes(),
                proof.direct_layout_bytes() + header + proof[0].capacity_bytes()
            );
            assert_eq!(
                ResourceCacheValue::Mips((*proof).clone()).retained_bytes(),
                proof.retained_bytes()
            );
        }
        let stats = cache.stats();
        assert_eq!(stats.entries, 2);
        assert_eq!(stats.preparations, 2);
        assert_eq!(stats.decoded_bytes, h.retained_bytes() + r.retained_bytes());
        assert_eq!(stats.total_bytes, stats.decoded_bytes);
        assert_eq!(stats.reserved_decoded_bytes, 0);
        assert_eq!(stats.scratch_bytes, 0);
    });
}

#[test]
fn bad_hdr_bytes_and_small_cache_budget_reject_without_replacing_live_mips_or_leaking_reservations()
{
    pollster::block_on(async {
        // Lower one existing limit; all other cache limits retain their production defaults.
        let cache = Arc::new(ResourceCache::new(ResourceCacheLimits {
            max_scratch_bytes: 32,
            ..Default::default()
        }));
        let good_bytes: Arc<[u8]> = Arc::from([0u8; 8]);
        let good = texture(PixelFormat::Rgba16Float, 1, &good_bytes);
        let good_textures = BTreeMap::from([(version(1), good.clone())]);
        let good_blocks = BTreeMap::from([(BlobId::for_bytes(&good_bytes), good_bytes)]);
        let old = prepare(&cache, &good_textures, &good_blocks).await.unwrap();
        let old_mips = old.mips(version(1), &good).unwrap();
        let resident = cache.stats();

        for wrong_sha in [false, true] {
            let mut bytes = vec![0u8; 16];
            if !wrong_sha {
                bytes[14..16].copy_from_slice(&0x7e01u16.to_le_bytes());
            }
            let bad = texture(PixelFormat::Rgba16Float, 2, &bytes);
            let expected = bad.blocks[0].blob;
            if wrong_sha {
                bytes[0] ^= 1;
            }
            let blocks = BTreeMap::from([(expected, Arc::<[u8]>::from(bytes))]);
            let result = prepare(&cache, &BTreeMap::from([(version(2), bad)]), &blocks).await;
            assert!(
                matches!(result, Err(ref e) if e.code() == ProjectSessionErrorCode::InvalidRequest)
            );
            let after = cache.stats();
            assert_eq!(
                (after.entries, after.decoded_bytes, after.total_bytes),
                (
                    resident.entries,
                    resident.decoded_bytes,
                    resident.total_bytes
                )
            );
            assert_eq!(after.evictions, resident.evictions);
            assert_eq!(
                (
                    after.inflight,
                    after.reserved_decoded_bytes,
                    after.scratch_bytes
                ),
                (0, 0, 0)
            );
            assert!(Arc::ptr_eq(
                &old_mips,
                &old.mips(version(1), &good).unwrap()
            ));
        }

        let large_bytes: Arc<[u8]> = Arc::from([0u8; 64]);
        let large = texture(PixelFormat::Rgba16Float, 8, &large_bytes);
        let blocks = BTreeMap::from([(BlobId::for_bytes(&large_bytes), large_bytes)]);
        let before = cache.stats();
        let rejected = prepare(&cache, &BTreeMap::from([(version(3), large)]), &blocks).await;
        assert!(
            matches!(rejected, Err(ref e) if e.code() == ProjectSessionErrorCode::BudgetExceeded)
        );
        assert_eq!(
            cache.stats(),
            before,
            "scratch admission must precede producer and preserve ledger"
        );
        let warm = prepare(&cache, &good_textures, &good_blocks).await.unwrap();
        assert!(Arc::ptr_eq(
            &old_mips,
            &warm.mips(version(1), &good).unwrap()
        ));
        assert_eq!(cache.stats().preparations, before.preparations);
        assert_eq!(old_mips[0].bytes(), &[0u8; 8]);
        drop((old_mips, old, warm));
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
    });
}
