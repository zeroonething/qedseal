cmake_minimum_required(VERSION 3.16)
project(shop CXX)

add_library(pricing src/clamp.cpp)
target_include_directories(pricing PUBLIC include)

enable_testing()
add_executable(clamp_test tests/clamp_test.cpp)
target_link_libraries(clamp_test pricing)
add_test(NAME clamp_test COMMAND clamp_test)
