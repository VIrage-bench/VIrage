#pragma once

#include <shvi/natives_full.hpp>
#include <windows.h>
#include <share.h>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <memory>

namespace N = shvi::nativedb;
inline long long ticks() {
    LARGE_INTEGER value{};
    QueryPerformanceCounter(&value);
    return value.QuadPart;
}

inline bool usable(N::Vec3 position) {
    return std::isfinite(position.x) && std::isfinite(position.y) && std::isfinite(position.z)
        && (position.x != 0 || position.y != 0 || position.z != 0);
}

inline float distance(N::Vec3 a, N::Vec3 b) {
    return std::hypot(std::hypot(a.x - b.x, a.y - b.y), a.z - b.z);
}

struct Population {
    int pedestrians = -1;
    int vehicles = -1;
};

class Events {
public:
    explicit Events(std::FILE* file) : file_(file) {
        LARGE_INTEGER frequency{};
        QueryPerformanceFrequency(&frequency);
        frequency_ = frequency.QuadPart;
    }

    long long emit(const char* event, const char* name, N::Vec3 position = {}, float yaw = 0,
                   int hour = -1, const Population* population = nullptr, std::uint32_t weather = 0) const {
        const auto now = ticks();
        std::fprintf(file_, "{\"event\":\"%s\",\"name\":\"%s\",\"qpc_ticks\":%lld,\"qpc_hz\":%lld,"
                     "\"position\":[%.4f,%.4f,%.4f],\"yaw_deg\":%.3f,\"hour\":%d",
                     event, name, now, frequency_, position.x, position.y, position.z, yaw, hour);
        if (population) {
            std::fprintf(file_, ",\"population\":{\"pedestrians\":%d,\"vehicles\":%d,\"radius_m\":40}",
                         population->pedestrians, population->vehicles);
        }
        if (weather) std::fprintf(file_, ",\"weather_hash\":%u", weather);
        std::fputs("}\n", file_);
        std::fflush(file_);
        return now;
    }

    double since(long long start) const { return static_cast<double>(ticks() - start) / frequency_; }

private:
    std::FILE* file_;
    long long frequency_ = 0;
};

inline N::Vec3 player_position() {
    const auto ped = N::PLAYER::PLAYER_PED_ID();
    return (ped.lo || ped.hi) ? N::ENTITY::GET_ENTITY_COORDS(ped, true) : N::Vec3{};
}

inline bool in_game() {
    return N::CAM::IS_SCREEN_FADED_IN() && N::CAM::IS_GAMEPLAY_CAM_RENDERING()
        && N::PLAYER::IS_PLAYER_PLAYING(0);
}

using ScenarioFile = std::unique_ptr<std::FILE, decltype(&std::fclose)>;

inline ScenarioFile scenario_file() {
    ScenarioFile file(_fsopen("scenario.jsonl", "wb", _SH_DENYNO), &std::fclose);
    if (!file) shvi::api()->log("benchmark: cannot open scenario.jsonl");
    return file;
}

template <std::size_t Count>
bool check_natives(const Events& events, const char* const (&names)[Count]) {
    for (const auto* native : names) {
        if (!shvi::api()->native_exists(shvi::sdk::EngineHash(native))) {
            events.emit("error", native);
            return false;
        }
    }
    return true;
}

inline unsigned long scenario_setting(const char* name, unsigned long fallback) {
    char text[16]{};
    const auto length = GetEnvironmentVariableA(name, text, sizeof(text));
    char* end = nullptr;
    const auto value = length > 0 && length < sizeof(text) ? std::strtoul(text, &end, 10) : 0;
    return end && !*end ? value : fallback;
}

inline unsigned long scenario_duration() {
    return scenario_setting("BENCHMARK_SCENARIO_SECONDS", 0);
}

inline N::Vec3 wait_for_player(const Events& events) {
    N::Vec3 anchor{};
    long long stable_since = 0;
    const auto waiting = ticks();
    const auto timeout = scenario_setting("BENCHMARK_SCENARIO_STARTUP_TIMEOUT", 120);
    while (events.since(waiting) < timeout) {
        const auto candidate = in_game() ? player_position() : N::Vec3{};
        if (usable(candidate)) {
            if (!stable_since) stable_since = ticks();
            if (events.since(stable_since) >= 3) {
                anchor = candidate;
                break;
            }
        } else {
            stable_since = 0;
        }
        shvi::wait(100);
    }
    if (!usable(anchor)) {
        events.emit("error", "player_or_scene_unavailable");
        return {};
    }
    return anchor;
}
