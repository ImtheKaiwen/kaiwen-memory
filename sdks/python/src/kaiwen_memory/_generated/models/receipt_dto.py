from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.context_item_dto import ContextItemDto
    from ..models.delta_dto import DeltaDto
    from ..models.exclusion_dto import ExclusionDto


T = TypeVar("T", bound="ReceiptDto")


@_attrs_define
class ReceiptDto:
    """
    Attributes:
        budget_tokens (int):
        bytes_ (int):
        compiler_version (str):
        complete (bool):
        context_id (str):
        context_sha256 (str):
        created_at (str):
        delivery_state (str): `compiled`, `dispatched`, `confirmed` or `unknown`. None of them means "understood".
        destination (str):
        epoch (int):
        estimated_tokens (int):
        estimator (str): How tokens were counted: an estimate, not a model tokenizer.
        exclusions (list[ExclusionDto]):
        grant (str):
        items (list[ContextItemDto]):
        kind (str): `full` or `delta`.
        latency_us (int):
        max_bytes (int):
        policy_revision (int):
        policy_version (str):
        principal_id (str):
        profile (str):
        redacted (bool): Entries were removed because the caller may no longer see them.
        session_id (str):
        base_context_id (None | str | Unset):
        delta (DeltaDto | None | Unset):
        fallback_reason (None | str | Unset):
        memory_commit_seq (int | None | Unset): The commit the package describes; null when it is withheld from this
            caller.
        project_id (None | str | Unset):
        query_sha256 (None | str | Unset):
    """

    budget_tokens: int
    bytes_: int
    compiler_version: str
    complete: bool
    context_id: str
    context_sha256: str
    created_at: str
    delivery_state: str
    destination: str
    epoch: int
    estimated_tokens: int
    estimator: str
    exclusions: list[ExclusionDto]
    grant: str
    items: list[ContextItemDto]
    kind: str
    latency_us: int
    max_bytes: int
    policy_revision: int
    policy_version: str
    principal_id: str
    profile: str
    redacted: bool
    session_id: str
    base_context_id: None | str | Unset = UNSET
    delta: DeltaDto | None | Unset = UNSET
    fallback_reason: None | str | Unset = UNSET
    memory_commit_seq: int | None | Unset = UNSET
    project_id: None | str | Unset = UNSET
    query_sha256: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.delta_dto import DeltaDto

        budget_tokens = self.budget_tokens

        bytes_ = self.bytes_

        compiler_version = self.compiler_version

        complete = self.complete

        context_id = self.context_id

        context_sha256 = self.context_sha256

        created_at = self.created_at

        delivery_state = self.delivery_state

        destination = self.destination

        epoch = self.epoch

        estimated_tokens = self.estimated_tokens

        estimator = self.estimator

        exclusions = []
        for exclusions_item_data in self.exclusions:
            exclusions_item = exclusions_item_data.to_dict()
            exclusions.append(exclusions_item)

        grant = self.grant

        items = []
        for items_item_data in self.items:
            items_item = items_item_data.to_dict()
            items.append(items_item)

        kind = self.kind

        latency_us = self.latency_us

        max_bytes = self.max_bytes

        policy_revision = self.policy_revision

        policy_version = self.policy_version

        principal_id = self.principal_id

        profile = self.profile

        redacted = self.redacted

        session_id = self.session_id

        base_context_id: None | str | Unset
        if isinstance(self.base_context_id, Unset):
            base_context_id = UNSET
        else:
            base_context_id = self.base_context_id

        delta: dict[str, Any] | None | Unset
        if isinstance(self.delta, Unset):
            delta = UNSET
        elif isinstance(self.delta, DeltaDto):
            delta = self.delta.to_dict()
        else:
            delta = self.delta

        fallback_reason: None | str | Unset
        if isinstance(self.fallback_reason, Unset):
            fallback_reason = UNSET
        else:
            fallback_reason = self.fallback_reason

        memory_commit_seq: int | None | Unset
        if isinstance(self.memory_commit_seq, Unset):
            memory_commit_seq = UNSET
        else:
            memory_commit_seq = self.memory_commit_seq

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        query_sha256: None | str | Unset
        if isinstance(self.query_sha256, Unset):
            query_sha256 = UNSET
        else:
            query_sha256 = self.query_sha256

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "budget_tokens": budget_tokens,
                "bytes": bytes_,
                "compiler_version": compiler_version,
                "complete": complete,
                "context_id": context_id,
                "context_sha256": context_sha256,
                "created_at": created_at,
                "delivery_state": delivery_state,
                "destination": destination,
                "epoch": epoch,
                "estimated_tokens": estimated_tokens,
                "estimator": estimator,
                "exclusions": exclusions,
                "grant": grant,
                "items": items,
                "kind": kind,
                "latency_us": latency_us,
                "max_bytes": max_bytes,
                "policy_revision": policy_revision,
                "policy_version": policy_version,
                "principal_id": principal_id,
                "profile": profile,
                "redacted": redacted,
                "session_id": session_id,
            }
        )
        if base_context_id is not UNSET:
            field_dict["base_context_id"] = base_context_id
        if delta is not UNSET:
            field_dict["delta"] = delta
        if fallback_reason is not UNSET:
            field_dict["fallback_reason"] = fallback_reason
        if memory_commit_seq is not UNSET:
            field_dict["memory_commit_seq"] = memory_commit_seq
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if query_sha256 is not UNSET:
            field_dict["query_sha256"] = query_sha256

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.context_item_dto import ContextItemDto
        from ..models.delta_dto import DeltaDto
        from ..models.exclusion_dto import ExclusionDto

        d = dict(src_dict)
        budget_tokens = d.pop("budget_tokens")

        bytes_ = d.pop("bytes")

        compiler_version = d.pop("compiler_version")

        complete = d.pop("complete")

        context_id = d.pop("context_id")

        context_sha256 = d.pop("context_sha256")

        created_at = d.pop("created_at")

        delivery_state = d.pop("delivery_state")

        destination = d.pop("destination")

        epoch = d.pop("epoch")

        estimated_tokens = d.pop("estimated_tokens")

        estimator = d.pop("estimator")

        exclusions = []
        _exclusions = d.pop("exclusions")
        for exclusions_item_data in _exclusions:
            exclusions_item = ExclusionDto.from_dict(exclusions_item_data)

            exclusions.append(exclusions_item)

        grant = d.pop("grant")

        items = []
        _items = d.pop("items")
        for items_item_data in _items:
            items_item = ContextItemDto.from_dict(items_item_data)

            items.append(items_item)

        kind = d.pop("kind")

        latency_us = d.pop("latency_us")

        max_bytes = d.pop("max_bytes")

        policy_revision = d.pop("policy_revision")

        policy_version = d.pop("policy_version")

        principal_id = d.pop("principal_id")

        profile = d.pop("profile")

        redacted = d.pop("redacted")

        session_id = d.pop("session_id")

        def _parse_base_context_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        base_context_id = _parse_base_context_id(d.pop("base_context_id", UNSET))

        def _parse_delta(data: object) -> DeltaDto | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                delta_type_1 = DeltaDto.from_dict(data)

                return delta_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(DeltaDto | None | Unset, data)

        delta = _parse_delta(d.pop("delta", UNSET))

        def _parse_fallback_reason(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        fallback_reason = _parse_fallback_reason(d.pop("fallback_reason", UNSET))

        def _parse_memory_commit_seq(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        memory_commit_seq = _parse_memory_commit_seq(d.pop("memory_commit_seq", UNSET))

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        def _parse_query_sha256(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        query_sha256 = _parse_query_sha256(d.pop("query_sha256", UNSET))

        receipt_dto = cls(
            budget_tokens=budget_tokens,
            bytes_=bytes_,
            compiler_version=compiler_version,
            complete=complete,
            context_id=context_id,
            context_sha256=context_sha256,
            created_at=created_at,
            delivery_state=delivery_state,
            destination=destination,
            epoch=epoch,
            estimated_tokens=estimated_tokens,
            estimator=estimator,
            exclusions=exclusions,
            grant=grant,
            items=items,
            kind=kind,
            latency_us=latency_us,
            max_bytes=max_bytes,
            policy_revision=policy_revision,
            policy_version=policy_version,
            principal_id=principal_id,
            profile=profile,
            redacted=redacted,
            session_id=session_id,
            base_context_id=base_context_id,
            delta=delta,
            fallback_reason=fallback_reason,
            memory_commit_seq=memory_commit_seq,
            project_id=project_id,
            query_sha256=query_sha256,
        )

        receipt_dto.additional_properties = d
        return receipt_dto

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
