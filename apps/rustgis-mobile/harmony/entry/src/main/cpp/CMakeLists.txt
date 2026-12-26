# The N-API module ArkTS imports as `libentry.so` (see harmony_bridge.cpp).
cmake_minimum_required(VERSION 3.5.0)
project(rustgis_harmony)

set(NATIVERENDER_ROOT_PATH ${CMAKE_CURRENT_SOURCE_DIR})
include_directories(${NATIVERENDER_ROOT_PATH} ${NATIVERENDER_ROOT_PATH}/include)

# Prebuilt Rust shell (librustgis_mobile.so), built by build-hap.sh into <module>/libs/<abi>/.
if(NOT OHOS_ARCH)
    set(OHOS_ARCH arm64-v8a)
endif()
set(RUSTGIS_LIB_DIR ${NATIVERENDER_ROOT_PATH}/../../../libs/${OHOS_ARCH})
add_library(rustgis_mobile SHARED IMPORTED)
# The Rust cdylib has no SONAME; without this CMake passes its absolute host path to the linker
# and libentry.so would record that path as DT_NEEDED instead of `librustgis_mobile.so`.
set_target_properties(rustgis_mobile PROPERTIES
    IMPORTED_LOCATION ${RUSTGIS_LIB_DIR}/librustgis_mobile.so
    IMPORTED_NO_SONAME TRUE)

add_library(entry SHARED harmony_bridge.cpp)
target_link_libraries(entry PUBLIC libace_napi.z.so libhilog_ndk.z.so libnative_window.so rustgis_mobile)