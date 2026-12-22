# libcast.so: receptor AirPlay (UxPlay) con salida por MediaCodec y AAudio.
cmake_minimum_required(VERSION 3.18)
project(cast C CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_C_VISIBILITY_PRESET hidden)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(UX ${DEPS}/UxPlay/lib)
set(PL ${DEPS}/libplist)
set(AL ${DEPS}/alac/codec)
include_directories(${OPENSSL}/include ${PL}/include ${PL}/libcnary/include
  ${UX} ${UX}/playfair ${UX}/fairplay_v2 ${UX}/llhttp ${UX}/mdnsd)

file(GLOB PLIST_SRC ${PL}/src/*.c ${PL}/libcnary/*.c)
add_library(plist STATIC ${PLIST_SRC})
target_compile_definitions(plist PRIVATE HAVE_STRNDUP HAVE_GMTIME_R HAVE_LOCALTIME_R HAVE_TIMEGM HAVE_TM_TM_GMTOFF
  HAVE_TM_TM_ZONE HAVE_STDINT_H PACKAGE_VERSION="2.7")
target_include_directories(plist PRIVATE ${PL}/src)
target_compile_options(plist PRIVATE -w)

file(GLOB UX_SRC ${UX}/*.c ${UX}/playfair/*.c ${UX}/fairplay_v2/*.c ${UX}/llhttp/*.c ${UX}/mdnsd/*.c)
add_library(airplay STATIC ${UX_SRC})
target_compile_definitions(airplay PRIVATE STANDALONE TARGET_POSIX _LINUX _REENTRANT _LARGEFILE64_SOURCE
  _FILE_OFFSET_BITS=64 NOHOLD PLIST_210 PLIST_230 OPENSSL_API_COMPAT=0x10101000L)
target_compile_options(airplay PRIVATE -w)
# En Android gethostname() da siempre "localhost", y mDNS anunciaria localhost.local: se usa un nombre propio.
set_source_files_properties(${UX}/mdnsd/dnssd_mdnsd.c PROPERTIES COMPILE_DEFINITIONS gethostname=cast_hostname
  COMPILE_OPTIONS -Wno-implicit-function-declaration)

add_library(alac STATIC ${AL}/ag_dec.c ${AL}/dp_dec.c ${AL}/matrix_dec.c ${AL}/ALACBitUtilities.c
  ${AL}/EndianPortable.c ${AL}/ALACDecoder.cpp)
target_include_directories(alac PUBLIC ${AL})
target_compile_options(alac PRIVATE -w)
# EndianPortable.c no reconoce ARM por su nombre moderno.
target_compile_definitions(alac PRIVATE TARGET_RT_LITTLE_ENDIAN=1)

add_library(cast SHARED cast.cpp)
target_compile_options(cast PRIVATE -Wall -Wextra)
target_link_libraries(cast airplay plist alac ${OPENSSL}/libcrypto.a log android mediandk aaudio -Wl,--gc-sections)
