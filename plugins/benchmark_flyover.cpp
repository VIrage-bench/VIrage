#include "benchmark_route.hpp"

#include <algorithm>
#include <optional>
#include <vector>

namespace {

constexpr float position_tolerance = 2.0f;
constexpr float actor_route_tolerance = 4.0f;
constexpr float camera_tolerance = 40.0f;
const char* required_natives[] = {
    "PLAYER_PED_ID", "GET_ENTITY_COORDS", "IS_SCREEN_FADED_IN", "SET_CLOCK_TIME",
    "IS_GAMEPLAY_CAM_RENDERING", "IS_PLAYER_PLAYING", "GET_FINAL_RENDERED_CAM_COORD",
    "FREEZE_ENTITY_POSITION", "SET_ENTITY_COORDS", "GET_CLOCK_HOURS",
};
const char* weather_natives[] = {"SET_WEATHER_TYPE", "GET_NEXT_WEATHER_TYPE_HASH_NAME"};
const char* smooth_natives[] = {"SET_ENTITY_COORDS_NO_OFFSET"};
const char* actor_natives[] = {"GET_ENTITY_HEIGHT_ABOVE_GROUND", "IS_PED_IN_ANY_VEHICLE",
    "SET_ENTITY_COLLISION", "GET_ENTITY_COLLISION_DISABLED",
    "START_PLAYER_TELEPORT", "GET_PLAYER_INDEX", "GET_ENTITY_HEADING",
    "TASK_FLY_TO_COORD", "SET_PED_GRAVITY", "SET_ENTITY_HAS_GRAVITY"};

using namespace benchmark_route;

void move_player(shvi_entity_ref ped, N::Vec3 position, bool smooth) {
    if (smooth) {
        N::ENTITY::SET_ENTITY_COORDS_NO_OFFSET(ped, position, false, false, false, -1.0f);
    } else {
        N::ENTITY::SET_ENTITY_COORDS(ped, position, false, false, false, false, -1.0f);
    }
}

bool can_move_player(shvi_entity_ref ped) {
    const auto current = N::PLAYER::PLAYER_PED_ID();
    if (current.lo != ped.lo || current.hi != ped.hi || !N::CAM::IS_SCREEN_FADED_IN()) return false;
    if (N::CAM::IS_GAMEPLAY_CAM_RENDERING()) return true;
    const auto camera = N::CAM::GET_FINAL_RENDERED_CAM_COORD();
    const auto player = N::ENTITY::GET_ENTITY_COORDS(ped, true);
    return usable(camera) && usable(player) && distance(camera, player) <= camera_tolerance;
}

bool check_position(const Events& events, shvi_entity_ref ped, N::Vec3 expected, N::Vec3& actual) {
    const auto current = N::PLAYER::PLAYER_PED_ID();
    actual = N::ENTITY::GET_ENTITY_COORDS(ped, true);
    if (current.lo != ped.lo || current.hi != ped.hi || !usable(actual)
        || distance(actual, expected) > position_tolerance) {
        events.emit("error", "flight_position_mismatch", usable(actual) ? actual : N::Vec3{});
        return false;
    }
    const auto checking = ticks();
    const char* camera_error = nullptr;
    N::Vec3 camera{};
    while (true) {
        camera = N::CAM::GET_FINAL_RENDERED_CAM_COORD();
        if (!N::CAM::IS_SCREEN_FADED_IN()) {
            camera_error = "camera_screen_faded";
        } else if (!usable(camera) || distance(camera, actual) > camera_tolerance) {
            camera_error = "camera_not_following_player";
        } else {
            return true;
        }
        if (events.since(checking) >= 0.45) break;
        shvi::wait(0);
    }
    events.emit("error", camera_error, usable(camera) ? camera : N::Vec3{});
    return false;
}

Population nearby_population(N::Vec3 center, shvi_entity_ref player) {
    if (!SHVI_API_HAS(shvi::api(), world_get_all)) return {};
    const auto count_nearby = [&](std::uint32_t kind) {
        shvi_entity_ref entities[512]{};
        const int count = shvi::api()->world_get_all(kind, entities, 512);
        if (count < 0 || count >= 512) return -1;
        int nearby = 0;
        for (int index = 0; index < count; ++index) {
            const auto entity = entities[index];
            if (entity.lo == player.lo && entity.hi == player.hi) continue;
            const auto position = N::ENTITY::GET_ENTITY_COORDS(entity, false);
            if (usable(position) && distance(position, center) <= 40) ++nearby;
        }
        return nearby;
    };
    return {count_nearby(SHVI_ENTITY_PED), count_nearby(SHVI_ENTITY_VEHICLE)};
}

class FrozenPlayer {
public:
    explicit FrozenPlayer(shvi_entity_ref ped) : ped_(ped) {
        N::ENTITY::FREEZE_ENTITY_POSITION(ped_, true);
    }
    bool disable_collision() {
        if (N::ENTITY::GET_ENTITY_COLLISION_DISABLED(ped_)) return true;
        N::ENTITY::SET_ENTITY_COLLISION(ped_, false, false, true);
        restore_collision_ = N::ENTITY::GET_ENTITY_COLLISION_DISABLED(ped_);
        return restore_collision_;
    }
    void enable_actor_motion() {
        actor_motion_ = true;
        N::ENTITY::FREEZE_ENTITY_POSITION(ped_, false);
        N::PED::SET_PED_GRAVITY(ped_, false);
        N::ENTITY::SET_ENTITY_HAS_GRAVITY(ped_, false);
    }
    ~FrozenPlayer() {
        if (restore_collision_) N::ENTITY::SET_ENTITY_COLLISION(ped_, true, true, true);
        if (actor_motion_) {
            N::PED::SET_PED_GRAVITY(ped_, true);
            N::ENTITY::SET_ENTITY_HAS_GRAVITY(ped_, true);
        }
        N::ENTITY::FREEZE_ENTITY_POSITION(ped_, false);
    }
    FrozenPlayer(const FrozenPlayer&) = delete;
    FrozenPlayer& operator=(const FrozenPlayer&) = delete;
private:
    shvi_entity_ref ped_;
    bool restore_collision_ = false;
    bool actor_motion_ = false;
};

void set_weather(std::uint32_t weather) {
    N::MISC::SET_WEATHER_TYPE(weather, true, true, false, 0.0f, false, true);
}

void run_flyover(void*) {
    const auto file = scenario_file();
    if (!file) return;
    const Events events(file.get());
    if (!check_natives(events, required_natives)) return;

    const auto seconds = scenario_duration();
    const auto hour = scenario_setting("BENCHMARK_FLIGHT_HOUR", 24);
    const auto hour_after_half = scenario_setting("BENCHMARK_FLIGHT_HOUR_AFTER_HALF", hour);
    auto weather = scenario_setting("BENCHMARK_FLIGHT_WEATHER", 0);
    const auto weather_after_half = scenario_setting("BENCHMARK_FLIGHT_WEATHER_AFTER_HALF", 0);
    const auto step_ms = scenario_setting("BENCHMARK_FLIGHT_STEP_MS", 0);
    const bool smooth = scenario_setting("BENCHMARK_FLIGHT_SMOOTH", 0) == 1;
    const bool actor = scenario_setting("BENCHMARK_FLIGHT_ACTOR", 0) == 1;
    const bool trace_enabled = scenario_setting("BENCHMARK_FLIGHT_TRACE", 0) == 1;
    const bool stationary = scenario_setting("BENCHMARK_FLIGHT_STATIONARY", 0) == 1;
    const bool input_route = scenario_setting("BENCHMARK_FLIGHT_INPUT", 0) == 1;
    const bool input_reposition = input_route && scenario_setting("BENCHMARK_FLIGHT_INPUT_REPOSITION", 0) == 1;
    const bool observe_only = stationary || input_route;
    N::Vec3 start{}, finish{};
    const bool valid_step = (smooth && step_ms == 0) || (step_ms >= 100 && step_ms <= 1000);
    if (seconds < 8 || seconds > 3600 || hour > 23 || hour_after_half > 23 || !valid_step
        || !route_point("BENCHMARK_FLIGHT_START", start)
        || !route_point("BENCHMARK_FLIGHT_END", finish)) {
        events.emit("error", "invalid_flight_route");
        return;
    }
    std::vector<N::Vec3> points{start};
    if (!read_waypoints(points)) {
        events.emit("error", "invalid_flight_waypoint");
        return;
    }
    points.push_back(finish);
    for (std::size_t index = 1; index < points.size(); ++index) {
        if (distance(points[index - 1], points[index]) <= position_tolerance) {
            events.emit("error", "invalid_flight_route");
            return;
        }
    }
    if ((weather || weather_after_half) && !check_natives(events, weather_natives)) return;
    if (smooth && !actor && !check_natives(events, smooth_natives)) return;
    if (actor && !check_natives(events, actor_natives)) return;
    std::vector<std::pair<float, double>> distance_samples;
    const auto flight_position = [&](double fraction) {
        if (actor) {
            const auto target = static_cast<float>(std::clamp(fraction, 0.0, 1.0)) * distance_samples.back().first;
            const auto next = std::lower_bound(distance_samples.begin(), distance_samples.end(), target,
                [](const auto& sample, float value) { return sample.first < value; });
            if (next == distance_samples.begin()) return points.front();
            if (next == distance_samples.end()) return points.back();
            const auto previous = next - 1;
            fraction = std::lerp(previous->second, next->second,
                (target - previous->first) / (next->first - previous->first));
        }
        return route_position(points, fraction, smooth);
    };
    const auto weather_readback = [&]() { return weather ? N::MISC::GET_NEXT_WEATHER_TYPE_HASH_NAME() : 0; };
    const auto anchor = wait_for_player(events);
    if (!usable(anchor)) return;

    const auto ped = N::PLAYER::PLAYER_PED_ID();
    if (!(ped.lo || ped.hi)) {
        events.emit("error", "player_unavailable");
        return;
    }
    N::CLOCK::SET_CLOCK_TIME(static_cast<int>(hour), 0, 0, false);
    shvi::wait(0);
    const auto reference_population = nearby_population(anchor, ped);
    events.emit("anchor", "player", anchor, 0, N::CLOCK::GET_CLOCK_HOURS(), &reference_population);
    if (weather) set_weather(weather);
    std::optional<FrozenPlayer> frozen;
    if (!observe_only && !actor) frozen.emplace(ped);
    const bool from_spawn = (observe_only && !input_reposition)
        || scenario_setting("BENCHMARK_FLIGHT_FROM_SPAWN", 0) == 1
        || (smooth && distance(anchor, start) <= position_tolerance);
    if (from_spawn) start = anchor;
    if (from_spawn) {
        events.emit("setup", "spawn", anchor);
    } else {
        events.emit("setup", "teleport", start);
        if (actor) {
            N::PLAYER::START_PLAYER_TELEPORT(N::PLAYER::GET_PLAYER_INDEX(), start,
                N::ENTITY::GET_ENTITY_HEADING(ped), false, false, false, false, false, false);
            const auto teleport = ticks();
            double ready_since = -1;
            while (events.since(teleport) < 20) {
                shvi::wait(0);
                const auto elapsed = events.since(teleport);
                if (distance(player_position(), start) > position_tolerance || !can_move_player(ped)) {
                    ready_since = -1;
                } else {
                    if (ready_since < 0) ready_since = elapsed;
                    if (elapsed - ready_since >= 1) break;
                }
            }
        } else {
            move_player(ped, start, smooth);
        }
    }
    if (actor) {
        frozen.emplace(ped);
        if (!from_spawn && (distance(player_position(), start) > position_tolerance
            || !can_move_player(ped))) {
            events.emit("error", "actor_start_teleport_unverified", player_position());
            return;
        }
    }
    const auto warmup = events.emit("phase", "warmup", from_spawn ? anchor : start);
    while (events.since(warmup) < (actor ? 14 : 8)) shvi::wait(0);

    N::Vec3 actual{};
    const auto departure = player_position();
    if (input_reposition && std::hypot(departure.x - start.x, departure.y - start.y) > position_tolerance) {
        events.emit("error", "input_route_departure_mismatch", departure);
        return;
    }
    if (!check_position(events, ped, input_reposition ? departure : start, actual)) return;
    if (actor && !frozen->disable_collision()) {
        events.emit("error", "actor_collision_disable_failed", actual);
        return;
    }
    if (actor) {
        frozen->enable_actor_motion();
        const auto departure = actual;
        const auto delta = distance(departure, points[1]);
        const auto lead = interpolate(departure, points[1], std::min(1.0, 12.0 / delta));
        const auto starting = ticks();
        double next_attempt = 0;
        while (distance(actual, departure) < 0.6f && events.since(starting) < 12.0) {
            const auto elapsed = events.since(starting);
            if (elapsed >= next_attempt) {
                N::TASK::TASK_FLY_TO_COORD(ped, 2.0f, lead, false, false);
                next_attempt = elapsed + 1.0;
            }
            shvi::wait(0);
            actual = player_position();
        }
        if (!usable(actual) || distance(actual, departure) < 0.6f || distance(actual, departure) > 2.0f) {
            events.emit("error", "actor_flight_task_did_not_start", actual);
            return;
        }
    }
    if (from_spawn || actor) points.front() = actual;
    if (actor) {
        distance_samples.emplace_back(0, 0);
        const auto count = (points.size() - 1) * 16;
        auto previous = points.front();
        float length = 0;
        for (std::size_t sample = 1; sample <= count; ++sample) {
            const double fraction = static_cast<double>(sample) / count;
            const auto current = route_position(points, fraction, smooth);
            length += distance(previous, current);
            distance_samples.emplace_back(length, fraction);
            previous = current;
        }
    }
    const auto population = nearby_population(actual, ped);
    const auto observed_hour = N::CLOCK::GET_CLOCK_HOURS();
    if (observed_hour != static_cast<int>(hour)) {
        events.emit("error", "flight_clock_readback_mismatch", actual, 0, observed_hour);
        return;
    }
    const auto flight = events.emit("phase", "flight", actual, 0, observed_hour, &population, weather_readback());
    constexpr const char* names[] = {"quarter", "half", "three_quarters"};
    const double movement_interval = step_ms / 1000.0;
    double next_move = actor ? 0 : movement_interval;
    N::Vec3 last_sample = actual;
    float travelled = 0;
    double next_sample = 1;
    ScenarioFile path_log(input_route ? _fsopen("flight-path.csv", "wb", _SH_DENYNO) : nullptr, &std::fclose);
    if (path_log) std::fputs("seconds,x,y,z\n", path_log.get());
    ScenarioFile actor_log(actor ? _fsopen("flight-actor.csv", "wb", _SH_DENYNO) : nullptr, &std::fclose);
    if (actor && !actor_log) {
        events.emit("error", "actor_telemetry_unavailable");
        return;
    }
    if (actor_log) std::fputs("seconds,x,y,z,agl_m,camera_m,route_error_m\n", actor_log.get());
    const auto sample_actor = [&](double elapsed) {
        actual = player_position();
        if (!usable(actual) || N::PED::IS_PED_IN_ANY_VEHICLE(ped, false, false, false)) {
            events.emit("error", "actor_in_vehicle_or_unavailable", actual);
            return false;
        }
        const auto agl = N::ENTITY::GET_ENTITY_HEIGHT_ABOVE_GROUND(ped, false);
        const auto camera = N::CAM::GET_FINAL_RENDERED_CAM_COORD();
        const auto camera_distance = distance(camera, actual);
        const auto route_error = distance(flight_position(elapsed / seconds), actual);
        std::fprintf(actor_log.get(), "%.3f,%.4f,%.4f,%.4f,%.2f,%.2f,%.2f\n",
                     elapsed, actual.x, actual.y, actual.z, agl, camera_distance, route_error);
        std::fflush(actor_log.get());
        if (!std::isfinite(agl) || agl < 3 || agl > 30) {
            events.emit("error", "actor_altitude_outside_bounds", actual);
            return false;
        }
        if (!N::CAM::IS_SCREEN_FADED_IN() || !usable(camera) || camera_distance > camera_tolerance
            || route_error > actor_route_tolerance) {
            events.emit("error", "actor_camera_or_route_unverified", actual);
            return false;
        }
        return true;
    };
    if (actor && !sample_actor(0)) return;
    ScenarioFile trace(trace_enabled ? _fsopen("flight-native.csv", "wb", _SH_DENYNO) : nullptr, &std::fclose);
    if (trace) std::fputs("qpc_ticks,event,x,y,z,thread_id\n", trace.get());
    const auto trace_move = [&](const char* event, N::Vec3 point) {
        if (!trace) return;
        std::fprintf(trace.get(), "%lld,%s,%.4f,%.4f,%.4f,%lu\n", ticks(), event, point.x, point.y, point.z, GetCurrentThreadId());
        std::fflush(trace.get());
    };
    const auto step_player = [&](N::Vec3 point, double horizon) {
        trace_move("before_move", point);
        if (actor) {
            const auto current = player_position();
            // Retarget ahead of the current time. Use measured progress to adjust
            // the task's requested movement blend, while the engine moves the ped.
            const auto travel = std::hypot(point.x - current.x, point.y - current.y);
            const auto blend = std::clamp(static_cast<float>(travel / horizon * 0.85), 0.1f, 6.0f);
            N::TASK::TASK_FLY_TO_COORD(ped, blend, point, false, false);
        } else {
            move_player(ped, point, smooth);
        }
        trace_move("move_returned", point);
    };
    for (int section = 1; section <= 4; ++section) {
        const double checkpoint = section * seconds / 4.0;
        auto elapsed = events.since(flight);
        while (elapsed < checkpoint) {
            if (input_route && elapsed >= next_sample) {
                const auto position = player_position();
                if (usable(position)) {
                    travelled += distance(position, last_sample);
                    last_sample = position;
                    if (path_log) {
                        std::fprintf(path_log.get(), "%.3f,%.4f,%.4f,%.4f\n", elapsed, position.x, position.y, position.z);
                        std::fflush(path_log.get());
                    }
                }
                next_sample = elapsed + 1;
            }
            if (actor && elapsed >= next_sample) {
                if (!sample_actor(elapsed)) return;
                next_sample = elapsed + 1;
            }
            if (!observe_only && elapsed >= next_move) {
                const auto horizon = actor ? std::max(0.5, std::min(5.0, seconds - elapsed)) : 0.0;
                const auto point = flight_position(std::min(1.0, (elapsed + horizon) / seconds));
                if (can_move_player(ped)) step_player(point, horizon);
                else trace_move("move_skipped", point);
                next_move = elapsed + movement_interval;
            }
            shvi::wait(0);
            elapsed = events.since(flight);
        }
        const auto point = observe_only ? player_position() : flight_position(checkpoint / seconds);
        if (!observe_only && !actor) {
            if (!can_move_player(ped)) {
                events.emit("error", "player_or_camera_unavailable_at_checkpoint", player_position());
                return;
            }
            step_player(point, 0);
        }
        next_move = events.since(flight) + movement_interval;
        shvi::wait(0);
        if (stationary) actual = point;
        else if (!check_position(events, ped, point, actual)) return;
        if (actor && !sample_actor(checkpoint)) return;
        if (input_route && travelled < 2.0f) {
            events.emit("error", "input_route_player_did_not_move", actual);
            return;
        }
        travelled = 0;
        if (section == 2 && (hour_after_half != hour || weather_after_half)) {
            if (hour_after_half != hour) N::CLOCK::SET_CLOCK_TIME(static_cast<int>(hour_after_half), 0, 0, false);
            if (weather_after_half) {
                weather = weather_after_half;
                set_weather(weather);
            }
            shvi::wait(0);
        }
        const auto current_hour = N::CLOCK::GET_CLOCK_HOURS();
        if (section == 2 && hour_after_half != hour && current_hour != static_cast<int>(hour_after_half)) {
            events.emit("error", "flight_clock_readback_mismatch", actual, 0, current_hour);
            return;
        }
        const auto checkpoint_population = nearby_population(actual, ped);
        if (section < 4) {
            events.emit("checkpoint", names[section - 1], actual, 0, current_hour,
                        &checkpoint_population, weather_readback());
        } else {
            events.emit("finish", "flyover", actual, 0, current_hour, &checkpoint_population, weather_readback());
        }
    }
}

}  // namespace

extern "C" SHVI_PLUGIN_EXPORT int shvi_plugin_load(const shvi_api* api) {
    if (!shvi_api_compatible(api) || !SHVI_API_HAS(api, native_exists)) return SHVI_E_ABI_MISMATCH;
    shvi::api() = api;
    return api->script_register(SHVI_THIS_MODULE, run_flyover, nullptr);
}
