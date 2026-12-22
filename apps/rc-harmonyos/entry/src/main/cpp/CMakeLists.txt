cmake_minimum_required(VERSION 3.16)
project(rc_harmonyos LANGUAGES CXX)
add_library(entry SHARED bridge.cpp media.cpp)
target_compile_features(entry PRIVATE cxx_std_17)
target_compile_options(entry PRIVATE -O2 -fexceptions)
target_link_options(entry PRIVATE -Wl,--exclude-libs,ALL -Wl,--no-undefined)
target_link_libraries(entry PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../../../build-native/${OHOS_ARCH}/librc_core.a"
    libace_napi.z.so libhilog_ndk.z.so libnative_window.so libnative_media_codecbase.so
    libnative_media_core.so libnative_media_vdec.so libohaudio.so dl m)
