"""scripts/tool.py module."""

import json


def main():
    print(json.dumps({"sum": sum(range(5))}))


if __name__ == "__main__":
    main()
