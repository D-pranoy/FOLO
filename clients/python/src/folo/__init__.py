"""An async client for the FOLO controller's API (docs/specs/client-library.md)."""

from importlib.metadata import version

from . import models
from .client import FoloClient
from .errors import (
    FoloApiError,
    FoloAuthenticationError,
    FoloConnectionError,
    FoloError,
    FoloResponseError,
)
from .live import LiveChannel, LiveMessage, SignalFrame, SurfaceFrame

__version__ = version('python-folo')

__all__ = [
    'FoloApiError',
    'FoloAuthenticationError',
    'FoloClient',
    'FoloConnectionError',
    'FoloError',
    'FoloResponseError',
    'LiveChannel',
    'LiveMessage',
    'SignalFrame',
    'SurfaceFrame',
    '__version__',
    'models',
]
