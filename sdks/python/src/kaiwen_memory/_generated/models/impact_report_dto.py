from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.body_diff_dto import BodyDiffDto
    from ..models.evidence_record_dto import EvidenceRecordDto
    from ..models.impact_node_dto import ImpactNodeDto
    from ..models.unaffected_edge_dto import UnaffectedEdgeDto
    from ..models.unaffected_support_dto import UnaffectedSupportDto
    from ..models.validity_change_dto import ValidityChangeDto


T = TypeVar("T", bound="ImpactReportDto")


@_attrs_define
class ImpactReportDto:
    """
    Attributes:
        conflicts (list[str]):
        current_revision (int):
        direct_dependents (list[ImpactNodeDto]):
        evidence (list[EvidenceRecordDto]):
        memory_id (str):
        proposal (str):
        proposed_validity_changes (list[ValidityChangeDto]):
        semantic (bool):
        state_token (str): Pass as `impact_token` when writing; a changed dependency closure makes the write fail
            with STALE_PREVIEW.
        transitive_dependents (list[ImpactNodeDto]):
        truncated (bool): The traversal limit was reached: the real change would be refused.
        unaffected_edges (list[UnaffectedEdgeDto]):
        unaffected_support (list[UnaffectedSupportDto]):
        warnings (list[str]):
        workspace_id (str):
        diff (BodyDiffDto | None | Unset):
        proposed_revision (int | None | Unset):
    """

    conflicts: list[str]
    current_revision: int
    direct_dependents: list[ImpactNodeDto]
    evidence: list[EvidenceRecordDto]
    memory_id: str
    proposal: str
    proposed_validity_changes: list[ValidityChangeDto]
    semantic: bool
    state_token: str
    transitive_dependents: list[ImpactNodeDto]
    truncated: bool
    unaffected_edges: list[UnaffectedEdgeDto]
    unaffected_support: list[UnaffectedSupportDto]
    warnings: list[str]
    workspace_id: str
    diff: BodyDiffDto | None | Unset = UNSET
    proposed_revision: int | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.body_diff_dto import BodyDiffDto

        conflicts = self.conflicts

        current_revision = self.current_revision

        direct_dependents = []
        for direct_dependents_item_data in self.direct_dependents:
            direct_dependents_item = direct_dependents_item_data.to_dict()
            direct_dependents.append(direct_dependents_item)

        evidence = []
        for evidence_item_data in self.evidence:
            evidence_item = evidence_item_data.to_dict()
            evidence.append(evidence_item)

        memory_id = self.memory_id

        proposal = self.proposal

        proposed_validity_changes = []
        for proposed_validity_changes_item_data in self.proposed_validity_changes:
            proposed_validity_changes_item = (
                proposed_validity_changes_item_data.to_dict()
            )
            proposed_validity_changes.append(proposed_validity_changes_item)

        semantic = self.semantic

        state_token = self.state_token

        transitive_dependents = []
        for transitive_dependents_item_data in self.transitive_dependents:
            transitive_dependents_item = transitive_dependents_item_data.to_dict()
            transitive_dependents.append(transitive_dependents_item)

        truncated = self.truncated

        unaffected_edges = []
        for unaffected_edges_item_data in self.unaffected_edges:
            unaffected_edges_item = unaffected_edges_item_data.to_dict()
            unaffected_edges.append(unaffected_edges_item)

        unaffected_support = []
        for unaffected_support_item_data in self.unaffected_support:
            unaffected_support_item = unaffected_support_item_data.to_dict()
            unaffected_support.append(unaffected_support_item)

        warnings = self.warnings

        workspace_id = self.workspace_id

        diff: dict[str, Any] | None | Unset
        if isinstance(self.diff, Unset):
            diff = UNSET
        elif isinstance(self.diff, BodyDiffDto):
            diff = self.diff.to_dict()
        else:
            diff = self.diff

        proposed_revision: int | None | Unset
        if isinstance(self.proposed_revision, Unset):
            proposed_revision = UNSET
        else:
            proposed_revision = self.proposed_revision

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "conflicts": conflicts,
                "current_revision": current_revision,
                "direct_dependents": direct_dependents,
                "evidence": evidence,
                "memory_id": memory_id,
                "proposal": proposal,
                "proposed_validity_changes": proposed_validity_changes,
                "semantic": semantic,
                "state_token": state_token,
                "transitive_dependents": transitive_dependents,
                "truncated": truncated,
                "unaffected_edges": unaffected_edges,
                "unaffected_support": unaffected_support,
                "warnings": warnings,
                "workspace_id": workspace_id,
            }
        )
        if diff is not UNSET:
            field_dict["diff"] = diff
        if proposed_revision is not UNSET:
            field_dict["proposed_revision"] = proposed_revision

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.body_diff_dto import BodyDiffDto
        from ..models.evidence_record_dto import EvidenceRecordDto
        from ..models.impact_node_dto import ImpactNodeDto
        from ..models.unaffected_edge_dto import UnaffectedEdgeDto
        from ..models.unaffected_support_dto import (
            UnaffectedSupportDto,
        )
        from ..models.validity_change_dto import ValidityChangeDto

        d = dict(src_dict)
        conflicts = cast(list[str], d.pop("conflicts"))

        current_revision = d.pop("current_revision")

        direct_dependents = []
        _direct_dependents = d.pop("direct_dependents")
        for direct_dependents_item_data in _direct_dependents:
            direct_dependents_item = ImpactNodeDto.from_dict(
                direct_dependents_item_data
            )

            direct_dependents.append(direct_dependents_item)

        evidence = []
        _evidence = d.pop("evidence")
        for evidence_item_data in _evidence:
            evidence_item = EvidenceRecordDto.from_dict(evidence_item_data)

            evidence.append(evidence_item)

        memory_id = d.pop("memory_id")

        proposal = d.pop("proposal")

        proposed_validity_changes = []
        _proposed_validity_changes = d.pop("proposed_validity_changes")
        for proposed_validity_changes_item_data in _proposed_validity_changes:
            proposed_validity_changes_item = ValidityChangeDto.from_dict(
                proposed_validity_changes_item_data
            )

            proposed_validity_changes.append(proposed_validity_changes_item)

        semantic = d.pop("semantic")

        state_token = d.pop("state_token")

        transitive_dependents = []
        _transitive_dependents = d.pop("transitive_dependents")
        for transitive_dependents_item_data in _transitive_dependents:
            transitive_dependents_item = ImpactNodeDto.from_dict(
                transitive_dependents_item_data
            )

            transitive_dependents.append(transitive_dependents_item)

        truncated = d.pop("truncated")

        unaffected_edges = []
        _unaffected_edges = d.pop("unaffected_edges")
        for unaffected_edges_item_data in _unaffected_edges:
            unaffected_edges_item = UnaffectedEdgeDto.from_dict(
                unaffected_edges_item_data
            )

            unaffected_edges.append(unaffected_edges_item)

        unaffected_support = []
        _unaffected_support = d.pop("unaffected_support")
        for unaffected_support_item_data in _unaffected_support:
            unaffected_support_item = UnaffectedSupportDto.from_dict(
                unaffected_support_item_data
            )

            unaffected_support.append(unaffected_support_item)

        warnings = cast(list[str], d.pop("warnings"))

        workspace_id = d.pop("workspace_id")

        def _parse_diff(data: object) -> BodyDiffDto | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                diff_type_1 = BodyDiffDto.from_dict(data)

                return diff_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(BodyDiffDto | None | Unset, data)

        diff = _parse_diff(d.pop("diff", UNSET))

        def _parse_proposed_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        proposed_revision = _parse_proposed_revision(d.pop("proposed_revision", UNSET))

        impact_report_dto = cls(
            conflicts=conflicts,
            current_revision=current_revision,
            direct_dependents=direct_dependents,
            evidence=evidence,
            memory_id=memory_id,
            proposal=proposal,
            proposed_validity_changes=proposed_validity_changes,
            semantic=semantic,
            state_token=state_token,
            transitive_dependents=transitive_dependents,
            truncated=truncated,
            unaffected_edges=unaffected_edges,
            unaffected_support=unaffected_support,
            warnings=warnings,
            workspace_id=workspace_id,
            diff=diff,
            proposed_revision=proposed_revision,
        )

        impact_report_dto.additional_properties = d
        return impact_report_dto

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties
