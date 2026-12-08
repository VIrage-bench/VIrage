"""Turn a route_scout recording into the camera path of a fast, steady flight.

A drive recorded with route_scout (M) gives the shape of a route, with every lane
change and correction of the driver. `fly` keeps only the shape: it smooths the line
over tens of metres, lifts it, and flies it at a constant speed looking ahead, then
writes a camera path for a track's route.path.

    uv run --locked python path_tool.py fly path-6.csv tracks/zones/fast.csv \\
        --speed-kmh 180 --seconds 120 --height-m 10
"""

import argparse
import math
import sys
from pathlib import Path

from track_config import read_camera_path

HEADER = "seconds,x,y,z,pitch_deg,yaw_deg"


def resample(points, step):
    """Points every `step` metres along the polyline through `points`."""
    result = [points[0]]
    carried = 0.0
    for a, b in zip(points, points[1:], strict=False):
        length = math.dist(a, b)
        position = step - carried
        while position <= length:
            t = position / length
            result.append(tuple(a[i] + (b[i] - a[i]) * t for i in range(3)))
            position += step
        carried = length - (position - step)
    if math.dist(result[-1], points[-1]) > step / 2:
        result.append(points[-1])
    return result


def smooth(points, step, sigma_m):
    """Gaussian average of each point with its neighbours along the line."""
    reach = int(3 * sigma_m / step)
    weights = [math.exp(-0.5 * (k * step / sigma_m) ** 2) for k in range(-reach, reach + 1)]
    result = []
    for index in range(len(points)):
        total = 0.0
        sums = [0.0, 0.0, 0.0]
        for k, weight in zip(range(-reach, reach + 1), weights, strict=True):
            other = points[min(max(index + k, 0), len(points) - 1)]
            total += weight
            for axis in range(3):
                sums[axis] += weight * other[axis]
        result.append(tuple(value / total for value in sums))
    return result


def fly(args):
    samples = read_camera_path(args.recording.read_bytes(), args.recording.name)
    points = [sample[1:4] for sample in samples]
    # Drop the samples where the car stood still.
    points = [
        p
        for p, q in zip(points, points[1:] + [None], strict=True)
        if not q or math.dist(p, q) > 0.05
    ]
    if len(points) < 2:
        sys.exit("The recording does not move")
    step = 2.0
    # Smoothing shortens the line where it zigzagged: space it evenly again.
    line = resample(smooth(resample(points, step), step, args.smooth_m), step)
    line = [(x, y, z + args.height_m) for x, y, z in line]
    speed = args.speed_kmh / 3.6
    length = (len(line) - 1) * step
    seconds = args.seconds or length / speed
    if speed * seconds > length - args.look_ahead_m:
        sys.exit(
            f"The route is {length:.0f} m: {seconds:.0f} s at {args.speed_kmh:g} km/h needs "
            f"{speed * seconds + args.look_ahead_m:.0f} m. Record a longer drive, or lower "
            "--seconds or --speed-kmh."
        )

    def at(distance):
        index = min(distance / step, len(line) - 1.000001)
        whole = int(index)
        t = index - whole
        a, b = line[whole], line[whole + 1]
        return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))

    rows = [HEADER]
    for tick in range(round(seconds * 10) + 1):
        time = tick / 10
        here = at(speed * time)
        ahead = at(speed * time + args.look_ahead_m)
        dx, dy = ahead[0] - here[0], ahead[1] - here[1]
        yaw = math.degrees(math.atan2(-dx, dy))
        rows.append(
            f"{time:.3f},{here[0]:.4f},{here[1]:.4f},{here[2]:.4f},{args.pitch_deg:.3f},{yaw:.3f}"
        )
    args.output.write_text("\n".join(rows) + "\n", encoding="utf-8", newline="\n")
    print(
        f"{args.output}: {seconds:.0f} s at {args.speed_kmh:g} km/h over {speed * seconds:.0f} m "
        f"of a {length:.0f} m route, {args.height_m:g} m above the recorded camera"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(required=True)
    command = commands.add_parser("fly", help="a fast, steady flight along a recorded drive")
    command.add_argument("recording", type=Path, help="path-<n>.csv from route_scout")
    command.add_argument("output", type=Path, help="the camera path to write (.csv)")
    command.add_argument("--speed-kmh", type=float, default=180)
    command.add_argument("--seconds", type=float, help="flight length (default: the whole route)")
    command.add_argument("--height-m", type=float, default=10, help="lift above the recording")
    command.add_argument(
        "--smooth-m", type=float, default=40, help="how far lane changes are ironed out"
    )
    command.add_argument("--look-ahead-m", type=float, default=60, help="where the camera looks")
    command.add_argument("--pitch-deg", type=float, default=-6, help="negative looks down")
    command.set_defaults(run=fly)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
