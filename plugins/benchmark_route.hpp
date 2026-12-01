#pragma once

#include "benchmark_scene.hpp"
#include <algorithm>
#include <cctype>
#include <vector>

namespace benchmark_route {

inline bool parse_point(char*& cursor, N::Vec3& position) {
    for (auto* component : {&position.x, &position.y, &position.z}) {
        char* end = nullptr;
        *component = std::strtof(cursor, &end);
        if (end == cursor) return false;
        cursor = end;
    }
    while (std::isspace(static_cast<unsigned char>(*cursor))) ++cursor;
    return usable(position);
}

inline bool route_point(const char* setting, N::Vec3& position) {
    char text[128]{};
    const auto length = GetEnvironmentVariableA(setting, text, sizeof(text));
    char* cursor = text;
    return length && length < sizeof(text) && parse_point(cursor, position) && !*cursor;
}

inline bool read_waypoints(std::vector<N::Vec3>& points) {
    char text[2048]{};
    const auto length = GetEnvironmentVariableA("BENCHMARK_FLIGHT_VIA", text, sizeof(text));
    if (!length) return true;
    if (length >= sizeof(text)) return false;
    char* cursor = text;
    do {
        N::Vec3 point{};
        if (points.size() == 15 || !parse_point(cursor, point)) return false;
        points.push_back(point);
        if (!*cursor) return true;
    } while (*cursor++ == ';');
    return false;
}

inline N::Vec3 interpolate(N::Vec3 start, N::Vec3 finish, double fraction) {
    const auto t = static_cast<float>(fraction);
    return {std::lerp(start.x, finish.x, t), std::lerp(start.y, finish.y, t),
            std::lerp(start.z, finish.z, t), 0};
}

inline N::Vec3 route_position(const std::vector<N::Vec3>& points, double fraction, bool smooth) {
    const auto legs = points.size() - 1;
    const auto time = std::clamp(fraction, 0.0, 1.0) * legs;
    const auto leg = std::min(static_cast<std::size_t>(time), legs - 1);
    const auto local = static_cast<float>(time - leg);
    const auto from = points[leg], to = points[leg + 1];
    if (!smooth || legs == 1) return interpolate(from, to, local);

    const auto previous = points[leg ? leg - 1 : leg];
    const auto next = points[std::min(leg + 2, legs)];
    const auto square = local * local, cube = square * local;
    const auto component = [&](float a, float b, float c, float d) {
        return (2 * cube - 3 * square + 1) * b + (cube - 2 * square + local) * (c - a) / 2
             + (3 * square - 2 * cube) * c + (cube - square) * (d - b) / 2;
    };
    return {component(previous.x, from.x, to.x, next.x),
            component(previous.y, from.y, to.y, next.y),
            component(previous.z, from.z, to.z, next.z), 0};
}

}
