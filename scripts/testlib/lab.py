"""Read device settings for live tests from a local JSON file."""

from functools import lru_cache
import json
import os
from pathlib import Path


LOCAL_CONFIG = Path(__file__).resolve().parents[2] / "Config" / "LiveTest.local.json"


@lru_cache(maxsize=2)
def _load(path):
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}
    except (OSError, ValueError):
        raise SystemExit(f"Cannot read live test configuration: {path}") from None
    if not isinstance(data, dict) or any(
        not isinstance(fields, dict) or any(not isinstance(value, str) for value in fields.values())
        for fields in data.values()
    ):
        raise SystemExit(f"Expected an object of device settings in {path}")
    return data


def device_value(role, field):
    return _settings().get(role, {}).get(field) or None


def _settings():
    path = os.environ.get("DESKMELT_LIVE_TEST_CONFIG")
    return _load(Path(path).expanduser() if path else LOCAL_CONFIG)


def device_name(role):
    """MCP server name or the name used in local evidence."""
    return device_value(role, "name") or role


def device_role(name):
    """Accept existing device names as alternatives to the public role names."""
    for role, fields in _settings().items():
        if fields.get("name") == name:
            return role
    return name


def add_device_argument(parser, option, role, field, **kwargs):
    value = device_value(role, field)
    parser.add_argument(option, default=value, required=value is None, **kwargs)


if __name__ == "__main__":
    import sys

    value = device_value(*sys.argv[1:])
    if value:
        print(value)
