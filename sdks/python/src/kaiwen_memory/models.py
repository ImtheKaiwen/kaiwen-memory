"""Result and request-description types returned by the client (generated from the contract).

These are plain ``attrs`` classes; unknown fields a later contract adds are kept in
``additional_properties`` rather than rejected.
"""

from __future__ import annotations

from ._generated.models import (
    CheckpointCreatedDto,
    CheckpointList,
    CheckpointStatusDto,
    CommitDiffDto,
    CommitPageDto,
    CommitSummaryDto,
    CompiledDto,
    ConsentDto,
    ConsentList,
    ConsentRevokedDto,
    EvidenceList,
    EvidenceWriteResponse,
    HealthDto,
    HistoryResponse,
    MemoryDto,
    MemoryPageDto,
    MemoryWriteResponse,
    OperationStatusDto,
    PrincipalDto,
    ProjectDto,
    ProjectList,
    PurgeDto,
    ReceiptDto,
    RelationList,
    RelationWriteResponse,
    RevisionDiffDto,
    SearchPageDto,
    SessionDto,
    SessionList,
    WorkspaceDto,
    WorkspaceList,
)
from .resources import ErasurePlan

__all__ = [
    "CheckpointCreatedDto", "CheckpointList", "CheckpointStatusDto", "CommitDiffDto", "CommitPageDto",
    "CommitSummaryDto", "CompiledDto", "ConsentDto", "ConsentList", "ConsentRevokedDto", "ErasurePlan",
    "EvidenceList", "EvidenceWriteResponse", "HealthDto", "HistoryResponse", "MemoryDto", "MemoryPageDto",
    "MemoryWriteResponse", "OperationStatusDto", "PrincipalDto", "ProjectDto", "ProjectList", "PurgeDto",
    "ReceiptDto", "RelationList", "RelationWriteResponse", "RevisionDiffDto", "SearchPageDto",
    "SessionDto", "SessionList", "WorkspaceDto", "WorkspaceList",
]
