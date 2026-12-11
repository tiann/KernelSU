//!
//! Kernel symbol maps (kallsyms recovery, BTF-assisted GKI ABI recovery) and
//! the list of symbols the bootstrap stub needs.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::kernel::btf::{KernelBtf, find_btf_candidates};

use crate::bytes::{
    align_up, checked_align_up_u64, find_subslice, read_i32, read_u16, read_u32, read_u64,
};
use crate::kernel::layout::ImageLayout;

pub const KALLSYMS_ALIGNMENT: usize = 8;
pub const KALLSYMS_TOKEN_COUNT: usize = 256;
pub const KALLSYMS_TOKEN_INDEX_SIZE: usize = KALLSYMS_TOKEN_COUNT * 2;
pub const KALLSYMS_MAX_TOKEN_LENGTH: usize = 512;
pub const KALLSYMS_MARKER_SEARCH_WINDOW: usize = 4 * 1024 * 1024;
pub const KALLSYMS_NAME_TAIL_SEARCH: usize = 0x40000;
pub const KALLSYMS_MIN_MARKERS: usize = 8;
pub const KALLSYMS_MAX_MARKERS: usize = 4096;

use crate::kernel::contract::KernelSymbolSpec;
pub use crate::kernel::contract::{MAXIMUM_LOAD_INFO_STORAGE_SIZE, MINIMUM_LOAD_INFO_STORAGE_SIZE};

#[derive(Clone, Debug)]
pub struct MapSymbol {
    pub address: u64,
    pub name: String,
}

#[derive(Debug)]
pub struct SymbolMap {
    pub entries: Vec<MapSymbol>,
    by_name: HashMap<String, Vec<usize>>,
    by_normalized_name: HashMap<String, Vec<usize>>,
}

impl SymbolMap {
    pub fn new(mut entries: Vec<MapSymbol>) -> Result<Self> {
        entries.retain(|entry| entry.address != 0);
        ensure!(
            !entries.is_empty(),
            "symbol map has no non-zero kernel addresses"
        );
        entries.sort_by(|left, right| {
            (left.address, left.name.as_str()).cmp(&(right.address, right.name.as_str()))
        });
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_normalized_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            by_name.entry(entry.name.clone()).or_default().push(index);
            by_normalized_name
                .entry(normalize_symbol(&entry.name).to_owned())
                .or_default()
                .push(index);
        }
        Ok(Self {
            entries,
            by_name,
            by_normalized_name,
        })
    }

    pub fn variants(&self, requested_name: &str) -> Vec<MapSymbol> {
        let mut unique = BTreeMap::<u64, MapSymbol>::new();
        if let Some(indices) = self
            .by_normalized_name
            .get(normalize_symbol(requested_name))
        {
            for &index in indices {
                let candidate = &self.entries[index];
                unique
                    .entry(candidate.address)
                    .or_insert_with(|| candidate.clone());
            }
        }
        unique.into_values().collect()
    }

    pub fn resolve(&self, requested_name: &str) -> Result<MapSymbol> {
        if let Some(indices) = self.by_name.get(requested_name) {
            let mut exact = BTreeMap::<u64, MapSymbol>::new();
            for &index in indices {
                let candidate = &self.entries[index];
                exact
                    .entry(candidate.address)
                    .or_insert_with(|| candidate.clone());
            }
            if exact.len() == 1 {
                return Ok(exact.into_values().next().expect("one exact symbol"));
            }
        }
        let candidates = self.variants(requested_name);
        if candidates.len() == 1 {
            return Ok(candidates[0].clone());
        }
        let rendered = candidates
            .iter()
            .take(8)
            .map(|candidate| format!("{}@0x{:x}", candidate.name, candidate.address))
            .collect::<Vec<_>>()
            .join(", ");
        if rendered.is_empty() {
            bail!("symbol {requested_name:?} was not found")
        }
        bail!("symbol {requested_name:?} is not unique: {rendered}")
    }

    pub fn resolve_module_symbol(&self, requested_name: &str) -> Option<MapSymbol> {
        self.resolve(requested_name).ok()
    }

    #[allow(dead_code)]
    pub fn next_address(&self, address: u64) -> Option<u64> {
        let index = self
            .entries
            .partition_point(|entry| entry.address <= address);
        self.entries.get(index).map(|entry| entry.address)
    }
}

struct ResolvedSymbol {
    symbol: MapSymbol,
    #[allow(dead_code)]
    allow_end: bool,
}

/// The symbols an architecture needs, resolved once against the kernel map.
///
/// Fields are looked up by the [`RequiredSymbolSpec::key`] the architecture
/// declared, so [`Self::get`] panics only when a key is asked for that
/// `resolve` was never given.
pub struct RequiredSymbols {
    symbols: BTreeMap<&'static str, ResolvedSymbol>,
    /// Specs declared [`RequiredSymbolSpec::optional`]; `None` means the kernel
    /// does not have them.
    optionals: BTreeMap<&'static str, Option<MapSymbol>>,
}

impl RequiredSymbols {
    pub fn resolve(specs: &[KernelSymbolSpec], symbols: &SymbolMap) -> Result<Self> {
        let mut resolved = BTreeMap::new();
        let mut optionals = BTreeMap::new();
        for spec in specs {
            match resolve_with_fallback(symbols, spec) {
                Ok(symbol) => {
                    if spec.required {
                        resolved.insert(
                            spec.canonical,
                            ResolvedSymbol {
                                symbol,
                                allow_end: spec.allow_end,
                            },
                        );
                    } else {
                        optionals.insert(spec.canonical, Some(symbol));
                    }
                }
                Err(error) => {
                    ensure!(
                        !spec.required,
                        "the kernel image does not provide required symbol {:?}: {error:#}",
                        spec.canonical
                    );
                    optionals.insert(spec.canonical, None);
                }
            }
        }
        Ok(Self {
            symbols: resolved,
            optionals,
        })
    }

    #[track_caller]
    pub fn get(&self, key: &str) -> &MapSymbol {
        &self
            .symbols
            .get(key)
            .unwrap_or_else(|| panic!("required symbol {key:?} is not in the spec list"))
            .symbol
    }

    /// An [`RequiredSymbolSpec::optional`] symbol, or `None` when the kernel
    /// does not provide it.
    #[track_caller]
    pub fn optional(&self, key: &str) -> Option<&MapSymbol> {
        self.optionals
            .get(key)
            .unwrap_or_else(|| panic!("optional symbol {key:?} is not in the spec list"))
            .as_ref()
    }

    pub fn image_base(&self) -> u64 {
        self.get("_text").address
    }

    #[cfg(feature = "arch-x86_64")]
    pub fn image_end(&self) -> u64 {
        self.get("_end").address
    }

    /// `_end - _text` has to be the image size, and every other symbol has to
    /// fall inside it.
    #[allow(dead_code)]
    pub fn validate_image_bounds(&self, image_size: usize) -> Result<()> {
        self.validate_image_bounds_with(image_size, ImageSpanPolicy::Exact)
    }

    /// Like [`Self::validate_image_bounds`], but the container's declared size
    /// may exceed `_end - _text` under [`ImageSpanPolicy::AllowTrailingMetadata`].
    #[allow(dead_code)]
    pub fn validate_image_bounds_with(
        &self,
        image_size: usize,
        policy: ImageSpanPolicy,
    ) -> Result<()> {
        let image_base = self.image_base();
        let image_end = self.get("_end").address;
        let image_end_offset = image_end
            .checked_sub(image_base)
            .context("_end is below _text")?;
        ensure!(
            image_span_matches(image_end_offset, image_size as u64, policy),
            "image_size=0x{image_size:x} does not match {}-{}=0x{image_end_offset:x}",
            self.get("_end").name,
            self.get("_text").name
        );

        for (key, resolved) in &self.symbols {
            let offset = resolved
                .symbol
                .address
                .checked_sub(image_base)
                .ok_or_else(|| {
                    anyhow!(
                        "required symbol {key}={}@0x{:x} is below the Image base",
                        resolved.symbol.name,
                        resolved.symbol.address
                    )
                })?;
            let maximum = if resolved.allow_end {
                image_size as u64
            } else {
                image_size.saturating_sub(1) as u64
            };
            ensure!(
                offset <= maximum,
                "required symbol {key}={}@0x{:x} is outside image_size",
                resolved.symbol.name,
                resolved.symbol.address
            );
        }
        Ok(())
    }
}

#[cfg(all(test, any(feature = "arch-arm64", feature = "arch-x86_64")))]
impl RequiredSymbols {
    /// Every spec resolved to a distinct synthetic address, for the tests that
    /// only care about which symbols an architecture asks for.
    pub fn synthetic(specs: &[KernelSymbolSpec]) -> Self {
        let mut symbols = BTreeMap::new();
        let mut optionals = BTreeMap::new();
        for (index, spec) in specs.iter().enumerate() {
            let address = 0xffff_ff80_0000_0000_u64 + 0x1000 * (index as u64 + 1);
            let symbol = MapSymbol {
                address,
                name: spec.canonical.to_owned(),
            };
            if spec.required {
                symbols.insert(
                    spec.canonical,
                    ResolvedSymbol {
                        symbol,
                        allow_end: spec.allow_end,
                    },
                );
            } else {
                optionals.insert(spec.canonical, Some(symbol));
            }
        }
        Self { symbols, optionals }
    }

    /// [`Self::synthetic`], but every optional symbol is missing: this is what
    /// a kernel without `printk` looks like.
    pub fn synthetic_without_optionals(specs: &[KernelSymbolSpec]) -> Self {
        let mut resolved = Self::synthetic(specs);
        for spec in specs.iter().filter(|spec| !spec.required) {
            resolved.optionals.insert(spec.canonical, None);
        }
        resolved
    }
}

fn resolve_with_fallback(symbols: &SymbolMap, spec: &KernelSymbolSpec) -> Result<MapSymbol> {
    let mut last_error = None;
    for name in spec.names() {
        match symbols.resolve(name) {
            Ok(symbol) => return Ok(symbol),
            Err(error) => last_error = Some(error),
        }
    }
    let error = last_error.unwrap_or_else(|| anyhow!("symbol {:?} was not found", spec.canonical));
    match spec.hint {
        Some(hint) => Err(error.context(hint)),
        None => Err(error),
    }
}

#[derive(Debug)]
pub struct RecoveredKallsyms {
    pub symbols: SymbolMap,
    pub layout: &'static str,
    pub count: usize,
}

#[derive(Debug)]
pub struct RecoveredKernelMetadata {
    pub kallsyms: RecoveredKallsyms,
    pub btf: Option<KernelBtf>,
}

pub use crate::kernel::contract::GkiAbi;

pub const GKI_ABI: GkiAbi = crate::kernel::contract::GKI_ABI_FALLBACK;

impl GkiAbi {
    pub fn apply_btf(mut self, btf: &KernelBtf) -> Result<Self> {
        if let Some(layout) = btf.load_info {
            self.load_info_structure_size = Some(layout.structure_size);
            self.load_info_storage_size = checked_align_up_u64(
                layout.structure_size.max(MINIMUM_LOAD_INFO_STORAGE_SIZE),
                16,
            )
            .context("BTF load_info storage size overflow")?;
            self.load_info_hdr_offset = layout.hdr_offset;
            self.load_info_len_offset = layout.len_offset;
        }
        self.validate()?;
        Ok(self)
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            self.load_info_storage_size > 0
                && self.load_info_storage_size <= MAXIMUM_LOAD_INFO_STORAGE_SIZE
                && self.load_info_storage_size.is_multiple_of(16),
            "invalid GKI load_info storage size"
        );
        let layout_size = self
            .load_info_structure_size
            .unwrap_or(self.load_info_storage_size);
        ensure!(
            layout_size > 0 && layout_size <= self.load_info_storage_size,
            "invalid GKI load_info structure size"
        );
        for (field, offset) in [
            ("hdr_offset", self.load_info_hdr_offset),
            ("len_offset", self.load_info_len_offset),
        ] {
            ensure!(
                offset.is_multiple_of(8) && offset.saturating_add(8) <= layout_size,
                "invalid GKI load_info {field}"
            );
        }
        Ok(())
    }
}

// Little-endian buffer helpers.
pub fn normalize_symbol(name: &str) -> &str {
    let mut end = name.len();
    for marker in ["$", ".llvm."] {
        if let Some(position) = name.find(marker) {
            end = end.min(position);
        }
    }
    let name = &name[..end];
    name.strip_suffix(".cfi_jt").unwrap_or(name)
}

// Kallsyms recovery.
pub fn parse_kallsyms_token_table_at(
    image: &[u8],
    start: usize,
    digit_offset: usize,
) -> Option<(Vec<Vec<u8>>, usize)> {
    if !start.is_multiple_of(KALLSYMS_ALIGNMENT) {
        return None;
    }

    let mut tokens = Vec::with_capacity(KALLSYMS_TOKEN_COUNT);
    let mut token_offsets = Vec::with_capacity(KALLSYMS_TOKEN_COUNT);
    let mut token_starts = Vec::with_capacity(KALLSYMS_TOKEN_COUNT);
    let mut position = start;
    for _ in 0..KALLSYMS_TOKEN_COUNT {
        token_starts.push(position);
        let search_end = position
            .checked_add(KALLSYMS_MAX_TOKEN_LENGTH + 1)?
            .min(image.len());
        let length = image
            .get(position..search_end)?
            .iter()
            .position(|byte| *byte == 0)?;
        let end = position.checked_add(length)?;
        let token = image.get(position..end)?;
        if token.iter().any(|byte| !(0x20..=0x7e).contains(byte)) {
            return None;
        }
        token_offsets.push(position.checked_sub(start)?);
        tokens.push(token.to_vec());
        position = end.checked_add(1)?;
    }

    if *token_starts.get(b'0' as usize)? != digit_offset {
        return None;
    }
    for &value in b"0123456789_abcdefghijklmnopqrstuvwxyzT" {
        if tokens.get(value as usize)?.as_slice() != [value] {
            return None;
        }
    }

    let token_index_offset = align_up(position, KALLSYMS_ALIGNMENT);
    if image
        .get(position..token_index_offset)?
        .iter()
        .any(|byte| *byte != 0)
    {
        return None;
    }
    let token_index_end = token_index_offset.checked_add(KALLSYMS_TOKEN_INDEX_SIZE)?;
    if token_index_end > image.len() || *token_offsets.last()? > u16::MAX as usize {
        return None;
    }
    for (index, &expected) in token_offsets.iter().enumerate() {
        let actual = read_u16(image, token_index_offset + index * 2).ok()?;
        if actual as usize != expected {
            return None;
        }
    }
    Some((tokens, token_index_offset))
}

pub fn find_kallsyms_token_tables(image: &[u8]) -> Vec<(Vec<Vec<u8>>, usize, usize)> {
    let mut digit_tokens = Vec::with_capacity(20);
    for value in b'0'..=b'9' {
        digit_tokens.extend_from_slice(&[value, 0]);
    }

    let mut candidates = BTreeMap::<usize, (Vec<Vec<u8>>, usize, usize)>::new();
    let mut search_from = 0;
    while let Some(digit_offset) = find_subslice(image, &digit_tokens, search_from) {
        let earliest = digit_offset.saturating_sub(b'0' as usize * (KALLSYMS_MAX_TOKEN_LENGTH + 1));
        let mut start = align_up(earliest, KALLSYMS_ALIGNMENT);
        while start <= digit_offset {
            if let Some((tokens, token_index_offset)) =
                parse_kallsyms_token_table_at(image, start, digit_offset)
            {
                candidates.insert(start, (tokens, start, token_index_offset));
            }
            start += KALLSYMS_ALIGNMENT;
        }
        search_from = digit_offset.saturating_add(1);
        if search_from >= image.len() {
            break;
        }
    }

    candidates.into_values().collect()
}

pub fn read_kallsyms_markers(image: &[u8], start: usize, limit: usize) -> Vec<u32> {
    if !start.is_multiple_of(KALLSYMS_ALIGNMENT) || start.saturating_add(8) > limit {
        return Vec::new();
    }
    let Ok(first) = read_u32(image, start) else {
        return Vec::new();
    };
    let Ok(second) = read_u32(image, start + 4) else {
        return Vec::new();
    };
    if first != 0 || !(0x200..=0x40000).contains(&second) {
        return Vec::new();
    }

    let mut markers = vec![first, second];
    let mut position = start + 8;
    while markers.len() < KALLSYMS_MAX_MARKERS && position.saturating_add(4) <= limit {
        let Ok(value) = read_u32(image, position) else {
            break;
        };
        let Some(delta) = value.checked_sub(*markers.last().expect("non-empty markers")) else {
            break;
        };
        if !(0x200..=0x40000).contains(&delta) {
            break;
        }
        markers.push(value);
        position += 4;
    }
    if markers.len() < KALLSYMS_MIN_MARKERS {
        Vec::new()
    } else {
        markers
    }
}

pub fn parse_kallsyms_name_spans(
    image: &[u8],
    names_offset: usize,
    count: usize,
    markers_offset: usize,
    markers: &[u32],
    uleb128_lengths: bool,
) -> Option<Vec<(usize, usize)>> {
    if count == 0 || markers.len() != count.div_ceil(256) {
        return None;
    }

    let mut spans = Vec::with_capacity(count);
    let mut position = names_offset;
    for index in 0..count {
        if index.is_multiple_of(256)
            && position.checked_sub(names_offset)? != markers[index / 256] as usize
        {
            return None;
        }
        if position >= markers_offset {
            return None;
        }
        let mut length = *image.get(position)? as usize;
        position += 1;
        if uleb128_lengths && length & 0x80 != 0 {
            if position >= markers_offset {
                return None;
            }
            let high = *image.get(position)? as usize;
            if high & 0x80 != 0 {
                return None;
            }
            length = (length & 0x7f) | (high << 7);
            position += 1;
        }
        if length == 0 || length > 0x3fff || position.checked_add(length)? > markers_offset {
            return None;
        }
        spans.push((position, length));
        position += length;
    }

    if align_up(position, KALLSYMS_ALIGNMENT) != markers_offset
        || image
            .get(position..markers_offset)?
            .iter()
            .any(|byte| *byte != 0)
    {
        return None;
    }
    Some(spans)
}

pub fn decode_kallsyms_names(
    image: &[u8],
    spans: &[(usize, usize)],
    tokens: &[Vec<u8>],
) -> Option<Vec<(u8, String)>> {
    const SYMBOL_TYPES: &[u8] = b"aAbBcCdDeEfFgGiInNpPrRsStTuUvVwW?-";

    let mut decoded = Vec::with_capacity(spans.len());
    for &(position, length) in spans {
        let encoded = image.get(position..position.checked_add(length)?)?;
        let expanded_length = encoded.iter().try_fold(0usize, |total, &index| {
            total.checked_add(tokens.get(index as usize)?.len())
        })?;
        if expanded_length > 4096 {
            return None;
        }
        let mut expanded = Vec::with_capacity(expanded_length);
        for &index in encoded {
            expanded.extend_from_slice(tokens.get(index as usize)?);
        }
        let (&kind, name_bytes) = expanded.split_first()?;
        if name_bytes.is_empty()
            || !SYMBOL_TYPES.contains(&kind)
            || name_bytes.iter().any(|byte| !(0x21..=0x7e).contains(byte))
        {
            return None;
        }
        decoded.push((kind, String::from_utf8(name_bytes.to_vec()).ok()?));
    }

    let names = decoded
        .iter()
        .map(|(_, name)| name.as_str())
        .collect::<HashSet<_>>();
    if ["_text", "_end", "load_module"]
        .iter()
        .any(|required| !names.contains(required))
    {
        return None;
    }
    Some(decoded)
}

pub type KallsymsNameTable = (usize, usize, usize, Vec<(u8, String)>);

pub fn find_kallsyms_names(
    image: &[u8],
    tokens: &[Vec<u8>],
    token_table_offset: usize,
) -> Vec<KallsymsNameTable> {
    let lower = token_table_offset.saturating_sub(KALLSYMS_MARKER_SEARCH_WINDOW);
    let mut marker_candidates = Vec::new();
    let mut position = align_up(lower, KALLSYMS_ALIGNMENT);
    while position.saturating_add(8) <= token_table_offset {
        let markers = read_kallsyms_markers(image, position, token_table_offset);
        if !markers.is_empty() {
            marker_candidates.push((position, markers));
        }
        position += KALLSYMS_ALIGNMENT;
    }

    let mut recovered = Vec::new();
    for (markers_offset, markers) in marker_candidates {
        let minimum_count = (markers.len() - 1) * 256 + 1;
        let maximum_count = markers.len() * 256;
        let Some(approximate_names) =
            markers_offset.checked_sub(*markers.last().expect("non-empty markers") as usize)
        else {
            continue;
        };
        let search_start = approximate_names.saturating_sub(KALLSYMS_NAME_TAIL_SEARCH);
        let mut num_syms_offset = approximate_names - approximate_names % KALLSYMS_ALIGNMENT;
        loop {
            if num_syms_offset.saturating_add(8) <= image.len() {
                let count = read_u32(image, num_syms_offset).unwrap_or(0) as usize;
                let padding_is_zero = image
                    .get(num_syms_offset + 4..num_syms_offset + 8)
                    .is_some_and(|padding| padding == [0; 4]);
                if (minimum_count..=maximum_count).contains(&count) && padding_is_zero {
                    let names_offset = num_syms_offset + KALLSYMS_ALIGNMENT;
                    let mut seen_spans: Vec<Vec<(usize, usize)>> = Vec::new();
                    for uleb128_lengths in [true, false] {
                        let Some(spans) = parse_kallsyms_name_spans(
                            image,
                            names_offset,
                            count,
                            markers_offset,
                            &markers,
                            uleb128_lengths,
                        ) else {
                            continue;
                        };
                        if seen_spans.contains(&spans) {
                            continue;
                        }
                        seen_spans.push(spans.clone());
                        if let Some(decoded) = decode_kallsyms_names(image, &spans, tokens) {
                            recovered.push((
                                num_syms_offset,
                                names_offset,
                                markers_offset,
                                decoded,
                            ));
                        }
                    }
                }
            }
            if num_syms_offset < search_start.saturating_add(KALLSYMS_ALIGNMENT) {
                break;
            }
            num_syms_offset -= KALLSYMS_ALIGNMENT;
        }
    }
    recovered
}

/// How strictly a recovered kallsyms table has to match the container declared
/// image size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageSpanPolicy {
    /// _end - _text must equal image_size exactly. This is the contract of an
    /// uncompressed ARM64 Image, whose header image_size never exceeds _end.
    Exact,
    /// Allow _end - _text to be a page-aligned prefix of image_size.
    ///
    /// On x86-64 the decompressed payload is an ELF whose PT_LOAD.p_memsz
    /// (kernel_total_size) is rounded up over trailing data that sits after
    /// _end: .eh_frame (SHF_ALLOC, e.g. +0x295000 on android12-5.10) or the
    /// zero-fill tail of the last segment (e.g. +0x4d000 on android17-6.18).
    /// _end is still page aligned and covers the vast majority of the image,
    /// so a page-aligned span that is at least half of image_size is accepted.
    #[cfg(feature = "arch-x86_64")]
    AllowTrailingMetadata,
}

/// Whether a recovered _end - _text span is compatible with image_size under
/// the given policy.
pub fn image_span_matches(span: u64, image_size: u64, policy: ImageSpanPolicy) -> bool {
    match policy {
        ImageSpanPolicy::Exact => span == image_size,
        #[cfg(feature = "arch-x86_64")]
        ImageSpanPolicy::AllowTrailingMetadata => {
            if span == image_size {
                return true;
            }
            // A page-aligned prefix that still covers most of the declared
            // image; the remainder is trailing .eh_frame/zero-fill metadata.
            span > 0
                && span & 0xfff == 0
                && span < image_size
                && image_size - span <= image_size / 2
        }
    }
}

pub fn decode_kallsyms_addresses(
    image: &[u8],
    image_size: usize,
    names: &[(u8, String)],
    offsets_offset: usize,
    relative_base_offset: usize,
    is_valid_kernel_addr: fn(u64) -> bool,
    image_span_policy: ImageSpanPolicy,
) -> Option<Vec<MapSymbol>> {
    let count = names.len();
    let offsets_end = offsets_offset.checked_add(count.checked_mul(4)?)?;
    if offsets_end > image.len()
        || relative_base_offset < offsets_end
        || relative_base_offset.checked_add(8)? > image.len()
        || image
            .get(offsets_end..relative_base_offset)?
            .iter()
            .any(|byte| *byte != 0)
    {
        return None;
    }
    let relative_base = read_u64(image, relative_base_offset).ok()?;
    if !is_valid_kernel_addr(relative_base) {
        return None;
    }

    let signed_offsets = (0..count)
        .map(|index| read_i32(image, offsets_offset + index * 4).ok())
        .collect::<Option<Vec<_>>>()?;
    let negative_count = signed_offsets.iter().filter(|offset| **offset < 0).count();
    let addresses = if negative_count * 2 >= count {
        signed_offsets
            .iter()
            .map(|&offset| {
                let address = if offset < 0 {
                    i128::from(relative_base) - 1 - i128::from(offset)
                } else {
                    i128::from(offset)
                };
                u64::try_from(address).ok()
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        (0..count)
            .map(|index| {
                relative_base
                    .checked_add(u64::from(read_u32(image, offsets_offset + index * 4).ok()?))
            })
            .collect::<Option<Vec<_>>>()?
    };

    if addresses.windows(2).any(|pair| pair[0] > pair[1]) {
        return None;
    }
    let text_addresses = addresses
        .iter()
        .zip(names)
        .filter_map(|(&address, (_, name))| (name == "_text").then_some(address))
        .collect::<Vec<_>>();
    let end_addresses = addresses
        .iter()
        .zip(names)
        .filter_map(|(&address, (_, name))| (name == "_end").then_some(address))
        .collect::<Vec<_>>();
    if text_addresses.len() != 1 || end_addresses.len() != 1 || text_addresses[0] != relative_base {
        return None;
    }
    let span = end_addresses[0].checked_sub(text_addresses[0])?;
    if !image_span_matches(span, image_size as u64, image_span_policy) {
        return None;
    }

    let ordinary_addresses = addresses
        .iter()
        .zip(names)
        .filter_map(|(&address, (kind, _))| {
            (!b"Aa".contains(kind) && address != 0).then_some(address)
        })
        .collect::<Vec<_>>();
    let in_image = ordinary_addresses
        .iter()
        .filter(|&&address| text_addresses[0] <= address && address <= end_addresses[0])
        .count();
    if ordinary_addresses.is_empty() || in_image * 100 < ordinary_addresses.len() * 90 {
        return None;
    }

    Some(
        addresses
            .into_iter()
            .zip(names)
            .map(|(address, (_, name))| MapSymbol {
                address,
                name: name.clone(),
            })
            .collect(),
    )
}

pub fn validate_kallsyms_btf_boundaries(
    layout: &dyn ImageLayout,
    symbols: &SymbolMap,
    btf_file_offset: usize,
    btf_size: usize,
) -> Result<()> {
    let image_base = symbols.resolve("_text")?;
    let btf_start = symbols.resolve("__start_BTF")?;
    let btf_stop = symbols.resolve("__stop_BTF")?;
    ensure!(
        btf_start.address >= image_base.address,
        "__start_BTF is below _text"
    );
    let recovered_offset = layout
        .content_offset_of(btf_start.address, image_base.address)
        .context("__start_BTF is not backed by the kernel image")?;
    let recovered_size = btf_stop
        .address
        .checked_sub(btf_start.address)
        .context("__stop_BTF is below __start_BTF")?;
    ensure!(
        recovered_offset == btf_file_offset,
        "kallsyms __start_BTF offset 0x{recovered_offset:x} does not match BTF file offset 0x{btf_file_offset:x}"
    );
    ensure!(
        recovered_size == btf_size as u64,
        "kallsyms BTF size 0x{recovered_size:x} does not match parsed BTF size 0x{btf_size:x}"
    );
    Ok(())
}

/// Recover the GKI kallsyms table and, when it exists, the vmlinux BTF blob
/// that bounds it.
///
/// `image` is the decompressed kernel, `image_size` is `_end - _text` and
/// `container` names it in the diagnostics ("Image", "bzImage").
#[allow(clippy::too_many_arguments)]
pub fn recover_kernel_metadata(
    layout: &dyn ImageLayout,
    image: &[u8],
    image_size: usize,
    container: &str,
    pointer_size: u64,
    is_valid_kernel_addr: fn(u64) -> bool,
    image_span_policy: ImageSpanPolicy,
    expected_arities: &[(&'static str, u16)],
) -> Result<RecoveredKernelMetadata> {
    let btf_candidates = find_btf_candidates(image);
    let token_tables = find_kallsyms_token_tables(image);
    let token_table_count = token_tables.len();
    let mut candidates = Vec::new();
    let mut complete_candidates = 0usize;

    for (tokens, token_table_offset, token_index_offset) in token_tables {
        let name_tables = find_kallsyms_names(image, &tokens, token_table_offset);
        for (num_syms_offset, _, _, names) in name_tables {
            let count = names.len();
            let old_relative_base_offset = num_syms_offset.saturating_sub(8);
            let old_offsets_offset =
                old_relative_base_offset.saturating_sub(align_up(count * 4, 8));
            let new_offsets_offset = align_up(
                token_index_offset + KALLSYMS_TOKEN_INDEX_SIZE,
                KALLSYMS_ALIGNMENT,
            );
            let new_relative_base_offset =
                align_up(new_offsets_offset + count * 4, KALLSYMS_ALIGNMENT);
            for (kallsyms_layout, offsets_offset, relative_base_offset) in
                crate::kernel::contract::kallsyms_layout_candidates(
                    old_offsets_offset,
                    old_relative_base_offset,
                    new_offsets_offset,
                    new_relative_base_offset,
                )
            {
                let Some(entries) = decode_kallsyms_addresses(
                    image,
                    image_size,
                    &names,
                    offsets_offset,
                    relative_base_offset,
                    is_valid_kernel_addr,
                    image_span_policy,
                ) else {
                    continue;
                };
                complete_candidates += 1;
                let recovered = RecoveredKallsyms {
                    symbols: SymbolMap::new(entries)?,
                    layout: kallsyms_layout,
                    count,
                };
                candidates.push(recovered);
            }
        }
    }

    let mut boundary_matches = Vec::new();
    for (kallsyms_index, kallsyms) in candidates.iter().enumerate() {
        for (btf_index, btf) in btf_candidates.iter().enumerate() {
            if validate_kallsyms_btf_boundaries(
                layout,
                &kallsyms.symbols,
                btf.file_offset(),
                btf.size(),
            )
            .is_ok()
            {
                boundary_matches.push((kallsyms_index, btf_index));
            }
        }
    }

    if boundary_matches.len() > 1 {
        bail!(
            "cannot uniquely match vmlinux BTF to GKI kallsyms in {container} ({} token tables, {complete_candidates} complete kallsyms candidates, {} valid BTF blobs, {} boundary matches)",
            token_table_count,
            btf_candidates.len(),
            boundary_matches.len()
        );
    }

    if let Some((kallsyms_index, btf_index)) = boundary_matches.pop() {
        let kallsyms = candidates.swap_remove(kallsyms_index);
        let btf = btf_candidates[btf_index]
            .to_kernel_btf(pointer_size, expected_arities)
            .context("cannot parse vmlinux BTF selected by kallsyms boundaries")?;
        return Ok(RecoveredKernelMetadata {
            kallsyms,
            btf: Some(btf),
        });
    }

    if candidates.len() != 1 {
        bail!(
            "cannot uniquely recover GKI kallsyms from {container}: found {complete_candidates} complete kallsyms candidate(s) across {token_table_count} token table(s) with {} valid BTF blob(s) and no matching kallsyms/BTF boundary; the image may have stripped or non-standard kallsyms (CONFIG_KALLSYMS / CONFIG_KALLSYMS_BASE_RELATIVE / CONFIG_KALLSYMS_ALL) or an unusable BTF table",
            btf_candidates.len()
        );
    }
    Ok(RecoveredKernelMetadata {
        kallsyms: candidates.pop().expect("one kallsyms candidate"),
        btf: None,
    })
}

/// Recover the kernel release string and GKI `load_info` ABI.
pub fn recover_gki_abi(
    layout: &dyn ImageLayout,
    image: &[u8],
    image_base: u64,
    linux_banner: &MapSymbol,
    btf: Option<&KernelBtf>,
) -> Result<(String, GkiAbi)> {
    let offset = layout.offset_of(linux_banner.address, image_base, 4, &linux_banner.name)?;
    let bounded = image
        .get(offset..offset.saturating_add(1024).min(image.len()))
        .context("linux_banner is outside the kernel image")?;
    let end = bounded
        .iter()
        .position(|byte| *byte == 0)
        .context("linux_banner is not a bounded C string in the kernel image")?;
    let banner = std::str::from_utf8(&bounded[..end]).context("linux_banner is not ASCII")?;
    let release = crate::kernel::contract::release_from_banner_line(banner)
        .context("cannot recover the kernel release from linux_banner")?;
    let mut parts = release.splitn(3, '.');
    let major = parts
        .next()
        .context("kernel release has no major version")?
        .parse::<u32>()
        .context("kernel major version is invalid")?;
    let minor = parts
        .next()
        .context("kernel release has no minor version")?
        .parse::<u32>()
        .context("kernel minor version is invalid")?;
    ensure!(
        parts.next().is_some_and(|tail| !tail.is_empty()),
        "kernel release has no patch version"
    );
    if btf.is_none() {
        ensure!(
            crate::kernel::contract::gki_series_supported_without_btf(major, minor),
            "unsupported GKI kernel series {major}.{minor} without BTF; minimum supported series is {}.{}",
            crate::kernel::contract::MIN_GKI_SERIES_WITHOUT_BTF.0,
            crate::kernel::contract::MIN_GKI_SERIES_WITHOUT_BTF.1
        );
        log::warn!(
            "vmlinux BTF is absent for kernel {release}; falling back to default GKI struct load_info ABI offsets (hdr=0x{:x}, len=0x{:x}), which may mismatch unverified newer or non-GKI kernels",
            GKI_ABI.load_info_hdr_offset,
            GKI_ABI.load_info_len_offset
        );
    }
    let abi = match btf {
        Some(btf) => GKI_ABI.apply_btf(btf)?,
        None => GKI_ABI,
    };
    abi.validate()?;
    Ok((release.to_owned(), abi))
}

#[allow(dead_code)]
pub fn symbol_addresses(symbols: &SymbolMap, names: &[&str]) -> HashSet<u64> {
    names
        .iter()
        .flat_map(|name| symbols.variants(name))
        .map(|symbol| symbol.address)
        .collect()
}

#[allow(dead_code)]
pub fn is_text_boundary_symbol(name: &str) -> bool {
    name == "_etext"
        || name.starts_with("__stop_")
        || name.contains("___stop_")
        || name.ends_with("_text_end")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::btf::{KernelBtf, LoadInfoLayout};

    struct SegmentedLayout {
        segments: Vec<(usize, u64, usize)>,
        end: usize,
    }

    impl ImageLayout for SegmentedLayout {
        fn content_offset_of(&self, address: u64, image_base: u64) -> Option<usize> {
            let memory_offset = address.checked_sub(image_base)?;
            self.segments
                .iter()
                .find_map(|&(file_offset, seg_mem_offset, size)| {
                    (memory_offset >= seg_mem_offset
                        && memory_offset < seg_mem_offset + size as u64)
                        .then(|| file_offset + (memory_offset - seg_mem_offset) as usize)
                })
        }

        fn address_of(&self, content_offset: usize, image_base: u64) -> Option<u64> {
            self.segments
                .iter()
                .find_map(|&(file_offset, seg_mem_offset, size)| {
                    (content_offset >= file_offset && content_offset < file_offset + size).then(
                        || image_base + seg_mem_offset + (content_offset - file_offset) as u64,
                    )
                })
        }

        fn content_end(&self) -> usize {
            self.end
        }
    }

    #[test]
    fn segmented_layout_validates_btf_boundaries_and_recovers_6_18_abi() {
        let image_base = 0xffff_ffff_8100_0000_u64;
        // Segment 0: .text (mem 0x0..0x2000 -> file 0x1000..0x3000)
        // Segment 1: .rodata (mem 0x10000..0x14000 -> file 0x4000..0x8000)
        let layout = SegmentedLayout {
            segments: vec![(0x1000, 0x0, 0x2000), (0x4000, 0x10000, 0x4000)],
            end: 0x8000,
        };

        let btf_file_offset = 0x5200;
        let btf_size = 0x340;
        let btf_mem_offset = 0x11200_u64;
        let symbols = SymbolMap::new(vec![
            MapSymbol {
                address: image_base,
                name: "_text".to_owned(),
            },
            MapSymbol {
                address: image_base + btf_mem_offset,
                name: "__start_BTF".to_owned(),
            },
            MapSymbol {
                address: image_base + btf_mem_offset + btf_size as u64,
                name: "__stop_BTF".to_owned(),
            },
        ])
        .unwrap();

        validate_kallsyms_btf_boundaries(&layout, &symbols, btf_file_offset, btf_size).unwrap();
        assert!(
            validate_kallsyms_btf_boundaries(&layout, &symbols, btf_file_offset + 4, btf_size)
                .is_err()
        );

        let mut image = vec![0u8; 0x8000];
        let banner_file_offset = 0x4800;
        let banner_mem_offset = 0x10800_u64;
        let banner = b"Linux version 6.18.0-android17-0-gdeadbeef (gcc)\0";
        image[banner_file_offset..banner_file_offset + banner.len()].copy_from_slice(banner);
        let banner_symbol = MapSymbol {
            address: image_base + banner_mem_offset,
            name: "linux_banner".to_owned(),
        };
        let btf = KernelBtf {
            file_offset: btf_file_offset,
            size: btf_size,
            type_count: 10,
            load_info: Some(LoadInfoLayout {
                structure_size: 144,
                hdr_offset: 16,
                len_offset: 24,
            }),
            ..Default::default()
        };

        let (release, abi) =
            recover_gki_abi(&layout, &image, image_base, &banner_symbol, Some(&btf)).unwrap();
        assert_eq!(release, "6.18.0-android17-0-gdeadbeef");
        assert_eq!(abi.load_info_structure_size, Some(144));

        // Without BTF, < 5.10 is rejected while >= 5.10 is allowed.
        let old_banner = b"Linux version 5.4.250-gki (gcc)\0";
        image[banner_file_offset..banner_file_offset + old_banner.len()]
            .copy_from_slice(old_banner);
        assert!(recover_gki_abi(&layout, &image, image_base, &banner_symbol, None).is_err());
        assert!(recover_gki_abi(&layout, &image, image_base, &banner_symbol, Some(&btf)).is_ok());
    }

    #[test]
    fn image_span_policy_exact_requires_equality() {
        assert!(image_span_matches(0x1000, 0x1000, ImageSpanPolicy::Exact));
        assert!(!image_span_matches(0xfff, 0x1000, ImageSpanPolicy::Exact));
        assert!(!image_span_matches(0x1001, 0x1000, ImageSpanPolicy::Exact));
    }

    #[cfg(feature = "arch-x86_64")]
    #[test]
    fn image_span_policy_accepts_page_aligned_trailing_metadata() {
        // .eh_frame style overshoot (android12-5.10: +0x295000).
        assert!(image_span_matches(
            0x302c000,
            0x32c1000,
            ImageSpanPolicy::AllowTrailingMetadata
        ));
        // Zero-fill tail style overshoot (android17-6.18: +0x4d000).
        assert!(image_span_matches(
            0x3887000,
            0x38d4000,
            ImageSpanPolicy::AllowTrailingMetadata
        ));
        // Not page aligned -> rejected even under the relaxed policy.
        assert!(!image_span_matches(
            0x302c001,
            0x32c1000,
            ImageSpanPolicy::AllowTrailingMetadata
        ));
        // More than half of the image missing -> rejected.
        assert!(!image_span_matches(
            0x1000,
            0x4000,
            ImageSpanPolicy::AllowTrailingMetadata
        ));
        // Exact match is always accepted.
        assert!(image_span_matches(
            0x4000,
            0x4000,
            ImageSpanPolicy::AllowTrailingMetadata
        ));
    }

    #[test]
    fn next_address_uses_binary_search_with_duplicates() {
        let map = SymbolMap::new(vec![
            MapSymbol {
                address: 0x3000,
                name: "c".into(),
            },
            MapSymbol {
                address: 0x1000,
                name: "a".into(),
            },
            MapSymbol {
                address: 0x2000,
                name: "b2".into(),
            },
            MapSymbol {
                address: 0x2000,
                name: "b1".into(),
            },
        ])
        .unwrap();

        assert_eq!(map.next_address(0x0500), Some(0x1000));
        assert_eq!(map.next_address(0x1000), Some(0x2000));
        assert_eq!(map.next_address(0x1500), Some(0x2000));
        assert_eq!(map.next_address(0x2000), Some(0x3000));
        assert_eq!(map.next_address(0x3000), None);
        assert_eq!(map.next_address(0x4000), None);
    }
}
