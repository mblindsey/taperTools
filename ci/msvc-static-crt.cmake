# Used by CI on Windows: build libFLAC against the static MSVC runtime (/MT) so it
# links with Rust's `+crt-static` and the resulting taper.exe needs no runtime DLLs.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
