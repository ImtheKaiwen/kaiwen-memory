"""Kaiwen Memory Python SDK (experimental, unreleased: 0.1.0.dev0).

A client for the local, loopback-only HTTP API (``v1``) of the Kaiwen Memory daemon.
"""

from ._config import SUPPORTED_API, RetryPolicy, Token
from ._version import __version__
from .aclient import AsyncKaiwenMemory
from .client import KaiwenMemory
from .errors import (
    AlreadyExists,
    CompatibilityError,
    Conflict,
    ConfigurationError,
    CredentialContinuity,
    DaemonUnavailable,
    DomainError,
    Forbidden,
    IdempotencyMismatch,
    Internal,
    InvalidArgument,
    KaiwenError,
    NotFound,
    PayloadTooLarge,
    QueueFull,
    RateLimited,
    Timeout,
    TransportError,
    Unauthenticated,
    UnknownOutcome,
)
from ._resource_util import ErasurePlan

__all__ = [
    "SUPPORTED_API", "AlreadyExists", "AsyncKaiwenMemory", "CompatibilityError", "ConfigurationError", "Conflict", "CredentialContinuity",
    "DaemonUnavailable", "DomainError", "ErasurePlan", "Forbidden", "IdempotencyMismatch", "Internal", "InvalidArgument",
    "KaiwenError", "KaiwenMemory", "NotFound", "PayloadTooLarge", "QueueFull", "RateLimited", "RetryPolicy",
    "Timeout", "Token", "TransportError", "Unauthenticated", "UnknownOutcome", "__version__",
]
