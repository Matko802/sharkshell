use std::env;
use std::fs;
use std::path::PathBuf;

use naga::back::{glsl, spv};

fn main() {
    pkg_config::probe_library("libpipewire-0.3").expect("libpipewire-0.3 not found");
    println!("cargo:rerun-if-changed=src/gpu/shader.wgsl");
    let source = include_str!("src/gpu/shader.wgsl");
    let module = naga::front::wgsl::parse_str(source).expect("invalid WGSL");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("invalid WGSL module");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let mut binding_map = glsl::BindingMap::default();
    for (_, global) in module.global_variables.iter() {
        if let Some(binding) = &global.binding {
            if binding.group == 0 {
                binding_map.insert(binding.clone(), 0);
            }
        }
    }
    let glsl_options = glsl::Options {
        version: glsl::Version::Desktop(330),
        writer_flags: glsl::WriterFlags::empty(),
        binding_map,
        zero_initialize_workgroup_memory: true,
    };
    let spv_options = spv::Options {
        flags: spv::WriterFlags::empty(),
        ..spv::Options::default()
    };
    for (stage, name, file) in [
        (naga::ShaderStage::Vertex, "vs_main", "vert"),
        (naga::ShaderStage::Fragment, "fs_main", "frag"),
    ] {
        let pipeline = spv::PipelineOptions {
            shader_stage: stage,
            entry_point: name.to_string(),
        };
        let words = spv::write_vec(&module, &info, &spv_options, Some(&pipeline))
            .expect("spv generation failed");
        let mut bytes = Vec::with_capacity(words.len() * 4);
        for word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        fs::write(out_dir.join(format!("shader.{}.spv", file)), bytes).expect("write spv");
        let glsl_pipeline = glsl::PipelineOptions {
            shader_stage: stage,
            entry_point: name.to_string(),
            multiview: None,
        };
        let mut text = String::new();
        let mut writer = glsl::Writer::new(
            &mut text,
            &module,
            &info,
            &glsl_options,
            &glsl_pipeline,
            naga::proc::BoundsCheckPolicies::default(),
        )
        .expect("glsl writer init failed");
        writer.write().expect("glsl generation failed");
        fs::write(out_dir.join(format!("shader.{}.glsl", file)), text).expect("write glsl");
    }
}
