cmake_minimum_required(VERSION 3.16)
project(Spatial3D VERSION 0.10.0 LANGUAGES CXX)
if(WIN32)
  enable_language(RC)
endif()

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE Release)
endif()

option(S3D_BUILD_TESTS "Tests du moteur" ON)

# Runtime C++ statique : l'exe tourne sans redistribuable Visual C++
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

if(MSVC)
  add_compile_options(/utf-8 /W3)
  add_compile_definitions(_CRT_SECURE_NO_WARNINGS)
else()
  add_compile_options(-Wall -Wextra -Wno-unused-parameter)
endif()

if(WIN32)
  add_compile_definitions(NOMINMAX WIN32_LEAN_AND_MEAN)
endif()

# ---- Moteur Rust, lié à l’interface et à la ligne de commande ----
# L’HRTF KEMAR est embarquée dans le crate Rust (`res/hrtf_kemar_48k.bin`).
# Sous Windows, la chaîne WASAPI est le crate `spatial3d-wasapi`, inclus dans le moteur.
find_program(S3D_CARGO cargo REQUIRED)
set(S3D_RUST_DIR ${CMAKE_CURRENT_SOURCE_DIR}/rust)
if(MSVC)
  set(S3D_RUST_LIB ${S3D_RUST_DIR}/target/release/spatial3d_engine.lib)
  set(S3D_WASAPI_LIB ${S3D_RUST_DIR}/target/release/spatial3d_wasapi.lib)
  set(S3D_RUSTFLAGS "-C target-feature=+crt-static")
else()
  set(S3D_RUST_LIB ${S3D_RUST_DIR}/target/release/libspatial3d_engine.a)
  set(S3D_WASAPI_LIB ${S3D_RUST_DIR}/target/release/libspatial3d_wasapi.a)
  set(S3D_RUSTFLAGS "")
endif()
file(GLOB_RECURSE S3D_RUST_SRC CONFIGURE_DEPENDS
     ${S3D_RUST_DIR}/spatial3d-core/src/*.rs
     ${S3D_RUST_DIR}/spatial3d-wasapi/src/*.rs
     ${S3D_RUST_DIR}/spatial3d-engine/src/*.rs)
if(WIN32)
  set(S3D_RUST_PACKAGES -p spatial3d-engine -p spatial3d-wasapi)
else()
  set(S3D_RUST_PACKAGES -p spatial3d-engine)
endif()
add_custom_command(
  OUTPUT ${S3D_RUST_LIB}
  COMMAND ${CMAKE_COMMAND} -E env "RUSTFLAGS=${S3D_RUSTFLAGS}"
          ${S3D_CARGO} build --release ${S3D_RUST_PACKAGES} --manifest-path ${S3D_RUST_DIR}/Cargo.toml
  BYPRODUCTS ${S3D_WASAPI_LIB}
  DEPENDS ${S3D_RUST_SRC} ${S3D_RUST_DIR}/Cargo.toml ${S3D_RUST_DIR}/Cargo.lock
          ${S3D_RUST_DIR}/spatial3d-wasapi/Cargo.toml
          ${CMAKE_CURRENT_SOURCE_DIR}/res/hrtf_kemar_48k.bin
  WORKING_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}
  COMMENT "Compilation du moteur Rust"
  VERBATIM)
add_custom_target(spatial3d_rust DEPENDS ${S3D_RUST_LIB})
add_library(spatial3d_core STATIC IMPORTED GLOBAL)
set_target_properties(spatial3d_core PROPERTIES IMPORTED_LOCATION ${S3D_RUST_LIB})
add_dependencies(spatial3d_core spatial3d_rust)

# ---- Cœur portable (aucune dépendance) ----
add_library(s3dcore STATIC
  src/layout.cpp src/sources.cpp src/renderer.cpp src/dsp.cpp src/wav_writer.cpp src/wav_reader.cpp src/live_core.cpp)
target_include_directories(s3dcore PUBLIC src)
target_link_libraries(s3dcore PUBLIC spatial3d_core)
add_dependencies(s3dcore spatial3d_rust)
if(MSVC)
  # WaitOnAddress / WakeByAddress : synchronisation de la bibliothèque standard Rust
  target_link_libraries(s3dcore PUBLIC ws2_32 userenv bcrypt ntdll synchronization)
else()
  target_link_libraries(s3dcore PUBLIC gcc_s util rt pthread dl m)
endif()
if(WIN32)
  # Le moteur statique contient WASAPI : MMCSS, PROPVARIANT, erreurs WinRT.
  target_link_libraries(s3dcore PUBLIC ole32 oleaut32 propsys runtimeobject shell32 advapi32 avrt)
endif()

# ---- Exécutable ----
add_executable(spatial3d_cli src/main.cpp)
target_link_libraries(spatial3d_cli PRIVATE s3dcore)
# Windows ne distingue pas la casse : cible « spatial3d_cli » (projet distinct de « Spatial3D »), exe spatial3d-cli.exe
set_target_properties(spatial3d_cli PROPERTIES OUTPUT_NAME spatial3d-cli)
if(WIN32)
  target_sources(spatial3d_cli PRIVATE src/wasapi_output.cpp src/direct_capture.cpp src/live.cpp src/engine.cpp res/spatial3d.rc)
  target_link_libraries(spatial3d_cli PRIVATE advapi32)
  # propsys / oleaut32 / runtimeobject : PROPVARIANT et erreurs WinRT tirés par windows-rs
  target_link_libraries(spatial3d_cli PRIVATE ole32 oleaut32 propsys runtimeobject shell32 avrt)
  if(MINGW)
    target_link_options(spatial3d_cli PRIVATE -static-libgcc -static-libstdc++)
  endif()
endif()

# ---- Interface graphique (Windows) ----
if(WIN32)
  set(IMGUI_DIR ${CMAKE_SOURCE_DIR}/third_party/imgui)
  add_executable(Spatial3D WIN32
    src/gui_main.cpp src/ui.cpp src/engine.cpp src/wasapi_output.cpp src/direct_capture.cpp res/spatial3d.rc
    ${IMGUI_DIR}/imgui.cpp ${IMGUI_DIR}/imgui_draw.cpp ${IMGUI_DIR}/imgui_tables.cpp ${IMGUI_DIR}/imgui_widgets.cpp
    ${IMGUI_DIR}/backends/imgui_impl_win32.cpp ${IMGUI_DIR}/backends/imgui_impl_dx11.cpp)
  target_include_directories(Spatial3D PRIVATE ${IMGUI_DIR})
  target_compile_definitions(Spatial3D PRIVATE UNICODE _UNICODE)
  target_link_libraries(Spatial3D PRIVATE s3dcore d3d11 d3dcompiler dwmapi ole32 oleaut32 propsys runtimeobject shell32 comdlg32 advapi32 avrt)
  if(MINGW)
    target_link_options(Spatial3D PRIVATE -static-libgcc -static-libstdc++ -municode)
  endif()
endif()

# ---- Tests ----
if(S3D_BUILD_TESTS)
  enable_testing()
  add_executable(s3d_tests tests/test_core.cpp)
  target_link_libraries(s3d_tests PRIVATE s3dcore)
  if(WIN32)
    # s3d_tests lie spatial3d_engine, qui contient WASAPI. La lib statique Rust
    # ne propage pas avrt / propsys / oleaut32 / runtimeobject au lien MSVC.
    target_link_libraries(s3d_tests PRIVATE ole32 oleaut32 propsys runtimeobject shell32 advapi32 avrt)
  endif()
  add_test(NAME moteur COMMAND s3d_tests)
endif()
