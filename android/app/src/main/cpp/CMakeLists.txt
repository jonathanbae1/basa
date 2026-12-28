cmake_minimum_required(VERSION 3.22.1)
project(basa_whisper LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

# whisper.cpp 1.9.6, pinned by commit and archive hash; build-time source, never a runtime download.
set(WHISPER_CPP_COMMIT "96ec4d9823e9d0211944172da35f9f29134af990")
set(WHISPER_CPP_URL
    "https://github.com/ggml-org/whisper.cpp/archive/${WHISPER_CPP_COMMIT}.tar.gz")
set(WHISPER_CPP_SHA256 "4d46e659151f31535b3947e322a58b0c604d3cbe93dfb284294e989a19d25ad7")

# Static CPU-only engine: no shared ggml/whisper, no tests/examples/server, no OpenMP, no host tuning.
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_STATIC ON CACHE BOOL "" FORCE)
set(GGML_NATIVE OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)
set(GGML_BACKEND_DL OFF CACHE BOOL "" FORCE)
set(GGML_CPU_ALL_VARIANTS OFF CACHE BOOL "" FORCE)
set(GGML_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(GGML_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_IS_DEV OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_SERVER OFF CACHE BOOL "" FORCE)
set(WHISPER_CURL OFF CACHE BOOL "" FORCE)

include(FetchContent)
FetchContent_Declare(
    whisper_cpp
    URL ${WHISPER_CPP_URL}
    URL_HASH SHA256=${WHISPER_CPP_SHA256}
)
FetchContent_MakeAvailable(whisper_cpp)

add_library(basa_whisper SHARED whisper_jni.cpp)
target_include_directories(basa_whisper PRIVATE
    "${whisper_cpp_SOURCE_DIR}/include"
    "${whisper_cpp_SOURCE_DIR}/ggml/include"
)
target_link_libraries(basa_whisper PRIVATE whisper ggml)
target_compile_options(basa_whisper PRIVATE -Wall -Wextra)

if (ANDROID)
    # Android 15+ devices can run 16 KiB pages; link the JNI library for both 4 KiB and 16 KiB.
    target_link_options(basa_whisper PRIVATE
        "-Wl,-z,max-page-size=16384"
        "-Wl,-z,common-page-size=16384"
    )
endif()
