use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result, anyhow};
use naga::{
    Module, ResourceBinding,
    back::{hlsl, msl, spv},
    valid::{Capabilities, ModuleInfo, ValidationFlags, Validator},
};

use super::Output;

const SOURCE: &str = "crates/media/shaders/present.wgsl";
const VERTEX: &str = "present_vertex";
const FRAGMENT: &str = "present_fragment";
const TEXTURES: [u32; 3] = [0, 1, 2];
const SAMPLER: u32 = 3;
const UNIFORMS: u32 = 4;

pub(super) fn present(root: &Path) -> Result<Vec<Output>> {
    let source = fs::read_to_string(root.join(SOURCE)).with_context(|| format!("reading {SOURCE}"))?;
    let module =
        naga::front::wgsl::parse_str(&source).map_err(|error| anyhow!(error.emit_to_string(&source)))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|error| anyhow!(error.emit_to_string(&source)))?;
    Ok(vec![
        output(
            "crates/platform-apple/generated",
            "present.metal",
            metal(&module, &info)?.into_bytes(),
        ),
        output(
            "crates/platform-windows/generated",
            "present.hlsl",
            hlsl(&module, &info)?.into_bytes(),
        ),
        output(
            "crates/platform-linux/generated",
            "present.spv",
            spirv(&module, &info)?,
        ),
    ])
}

fn output(dir: &str, name: &str, content: Vec<u8>) -> Output {
    Output {
        dir: dir.into(),
        files: BTreeMap::from([(name.to_owned(), content)]),
    }
}

const fn binding(binding: u32) -> ResourceBinding {
    ResourceBinding { group: 0, binding }
}

fn metal(module: &Module, info: &ModuleInfo) -> Result<String> {
    let mut resources = msl::BindingMap::new();
    for (slot, texture) in (0u8..).zip(TEXTURES) {
        resources.insert(
            binding(texture),
            msl::BindTarget {
                texture: Some(slot),
                ..Default::default()
            },
        );
    }
    resources.insert(
        binding(SAMPLER),
        msl::BindTarget {
            sampler: Some(msl::BindSamplerTarget::Resource(0)),
            ..Default::default()
        },
    );
    resources.insert(
        binding(UNIFORMS),
        msl::BindTarget {
            buffer: Some(0),
            ..Default::default()
        },
    );
    let fragment = msl::EntryPointResources {
        resources,
        ..Default::default()
    };
    let options = msl::Options {
        lang_version: (2, 1),
        per_entry_point_map: BTreeMap::from([
            (VERTEX.to_owned(), msl::EntryPointResources::default()),
            (FRAGMENT.to_owned(), fragment),
        ]),
        fake_missing_bindings: false,
        ..Default::default()
    };
    let (source, _) = msl::write_string(module, info, &options, &msl::PipelineOptions::default())?;
    Ok(source)
}

fn hlsl(module: &Module, info: &ModuleInfo) -> Result<String> {
    let target = |register| hlsl::BindTarget {
        space: 0,
        register,
        ..Default::default()
    };
    let mut binding_map = hlsl::BindingMap::new();
    for (register, texture) in (0..).zip(TEXTURES) {
        binding_map.insert(binding(texture), target(register));
    }
    binding_map.insert(binding(SAMPLER), target(0));
    binding_map.insert(binding(UNIFORMS), target(0));
    let sampler_indices = hlsl::SamplerIndexBufferKey { group: 0 };
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_1,
        binding_map,
        sampler_buffer_binding_map: BTreeMap::from([(sampler_indices, target(SAMPLER))]),
        fake_missing_bindings: false,
        ..Default::default()
    };
    let pipeline = hlsl::PipelineOptions {
        entry_point: None,
        multisampled: false,
    };
    let mut source = String::new();
    hlsl::Writer::new(&mut source, &options, &pipeline).write(module, info, None)?;
    Ok(source)
}

fn spirv(module: &Module, info: &ModuleInfo) -> Result<Vec<u8>> {
    let options = spv::Options {
        lang_version: (1, 3),
        flags: spv::WriterFlags::ADJUST_COORDINATE_SPACE | spv::WriterFlags::LABEL_VARYINGS,
        ..Default::default()
    };
    let words = spv::write_vec(module, info, &options, None)?;
    Ok(words.iter().flat_map(|word| word.to_le_bytes()).collect())
}
