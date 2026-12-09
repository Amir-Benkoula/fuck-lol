fn main() {
    println!("cargo:rerun-if-changed=../schema/spike.proto");
    // Runs the protoc found on PATH (or in PROTOC).
    prost_build::compile_protos(&["../schema/spike.proto"], &["../schema"]).unwrap();
}
