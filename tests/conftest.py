import random

import pytest
from support.fixtures import FIXED_TIMESTAMP, FIXTURE_SEED, FixtureUnavailable, load_fixture


@pytest.fixture
def fixture_clock():
    return FIXED_TIMESTAMP


@pytest.fixture
def fixture_random():
    return random.Random(FIXTURE_SEED)


@pytest.fixture
def reference_manifest():
    try:
        return load_fixture()
    except FixtureUnavailable as error:
        pytest.fail(str(error), pytrace=False)


@pytest.fixture(autouse=True)
def require_integration_reference(request):
    if request.node.get_closest_marker("integration") is not None:
        request.getfixturevalue("reference_manifest")
