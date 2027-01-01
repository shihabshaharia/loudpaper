# transcribe.cpp in Loudpaper

This folder is [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) by Handy Computer, as published in the
`transcribe-cpp-sys` crate, version 0.6.0, under the MIT licence (see [LICENSE](LICENSE)), with the
[ggml](https://github.com/ggml-org/ggml) it carries (MIT, [ggml/LICENSE](ggml/LICENSE)) and what
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) lists. It isn't Loudpaper's own code. Loudpaper changed it in January
2027, for Cohere Transcribe 2.0 only; each change has "Loudpaper" in a comment beside it:

- `src/arch/cohere_v2/model.cpp`, `cohere_v2.h` and `capabilities.cpp`: the model can be given names and words to listen
  for, as Parakeet could already. The first piece of one gets a push of 2 and the rest 4, in natural-log units.
- `src/transcribe-phrase-boost.h` and `.cpp`: a word's first piece may have a push of its own.
- `src/arch/cohere_v2/model.cpp`: each token says how sure the model was of it, and reading stops when the text starts
  to repeat itself.
- `bindings/rust/sys/build.rs`: on Windows it's made for any processor with AVX2, not for the one that builds it, and has
  the C runtime inside when Rust does.
- The parts of ggml for graphics Loudpaper doesn't use are left out: CANN, CUDA, ET, Hexagon, HIP, MUSA, OpenCL,
  OpenVINO, RPC, SYCL, virtgpu, WebGPU, zDNN and ZenDNN. Metal, the processor's own, BLAS and Vulkan are here.
