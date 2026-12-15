from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.event_dto_payload_type_0 import EventDtoPayloadType0


T = TypeVar("T", bound="EventDto")


@_attrs_define
class EventDto:
    """
    Attributes:
        attempts (int):
        client_type (str):
        event_ts (str):
        event_type (str):
        id (str):
        ingested_at (str):
        principal_id (str):
        privacy (str):
        source_kind (str):
        source_ref (str):
        state (str):
        payload (EventDtoPayloadType0 | None | Unset): Redacted payload; null after retention purged it.
        processed_commit_seq (int | None | Unset): Set when processing produced a structured-memory commit; null also
            when the number is
            withheld from this caller.
        project_id (None | str | Unset):
        reason (None | str | Unset):
        session_id (None | str | Unset):
        source_offset (int | None | Unset):
    """

    attempts: int
    client_type: str
    event_ts: str
    event_type: str
    id: str
    ingested_at: str
    principal_id: str
    privacy: str
    source_kind: str
    source_ref: str
    state: str
    payload: EventDtoPayloadType0 | None | Unset = UNSET
    processed_commit_seq: int | None | Unset = UNSET
    project_id: None | str | Unset = UNSET
    reason: None | str | Unset = UNSET
    session_id: None | str | Unset = UNSET
    source_offset: int | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.event_dto_payload_type_0 import (
            EventDtoPayloadType0,
        )

        attempts = self.attempts

        client_type = self.client_type

        event_ts = self.event_ts

        event_type = self.event_type

        id = self.id

        ingested_at = self.ingested_at

        principal_id = self.principal_id

        privacy = self.privacy

        source_kind = self.source_kind

        source_ref = self.source_ref

        state = self.state

        payload: dict[str, Any] | None | Unset
        if isinstance(self.payload, Unset):
            payload = UNSET
        elif isinstance(self.payload, EventDtoPayloadType0):
            payload = self.payload.to_dict()
        else:
            payload = self.payload

        processed_commit_seq: int | None | Unset
        if isinstance(self.processed_commit_seq, Unset):
            processed_commit_seq = UNSET
        else:
            processed_commit_seq = self.processed_commit_seq

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        reason: None | str | Unset
        if isinstance(self.reason, Unset):
            reason = UNSET
        else:
            reason = self.reason

        session_id: None | str | Unset
        if isinstance(self.session_id, Unset):
            session_id = UNSET
        else:
            session_id = self.session_id

        source_offset: int | None | Unset
        if isinstance(self.source_offset, Unset):
            source_offset = UNSET
        else:
            source_offset = self.source_offset

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "attempts": attempts,
                "client_type": client_type,
                "event_ts": event_ts,
                "event_type": event_type,
                "id": id,
                "ingested_at": ingested_at,
                "principal_id": principal_id,
                "privacy": privacy,
                "source_kind": source_kind,
                "source_ref": source_ref,
                "state": state,
            }
        )
        if payload is not UNSET:
            field_dict["payload"] = payload
        if processed_commit_seq is not UNSET:
            field_dict["processed_commit_seq"] = processed_commit_seq
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if reason is not UNSET:
            field_dict["reason"] = reason
        if session_id is not UNSET:
            field_dict["session_id"] = session_id
        if source_offset is not UNSET:
            field_dict["source_offset"] = source_offset

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.event_dto_payload_type_0 import (
            EventDtoPayloadType0,
        )

        d = dict(src_dict)
        attempts = d.pop("attempts")

        client_type = d.pop("client_type")

        event_ts = d.pop("event_ts")

        event_type = d.pop("event_type")

        id = d.pop("id")

        ingested_at = d.pop("ingested_at")

        principal_id = d.pop("principal_id")

        privacy = d.pop("privacy")

        source_kind = d.pop("source_kind")

        source_ref = d.pop("source_ref")

        state = d.pop("state")

        def _parse_payload(data: object) -> EventDtoPayloadType0 | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                payload_type_0 = EventDtoPayloadType0.from_dict(data)

                return payload_type_0
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(EventDtoPayloadType0 | None | Unset, data)

        payload = _parse_payload(d.pop("payload", UNSET))

        def _parse_processed_commit_seq(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        processed_commit_seq = _parse_processed_commit_seq(
            d.pop("processed_commit_seq", UNSET)
        )

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        def _parse_reason(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        reason = _parse_reason(d.pop("reason", UNSET))

        def _parse_session_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        session_id = _parse_session_id(d.pop("session_id", UNSET))

        def _parse_source_offset(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        source_offset = _parse_source_offset(d.pop("source_offset", UNSET))

        event_dto = cls(
            attempts=attempts,
            client_type=client_type,
            event_ts=event_ts,
            event_type=event_type,
            id=id,
            ingested_at=ingested_at,
            principal_id=principal_id,
            privacy=privacy,
            source_kind=source_kind,
            source_ref=source_ref,
            state=state,
            payload=payload,
            processed_commit_seq=processed_commit_seq,
            project_id=project_id,
            reason=reason,
            session_id=session_id,
            source_offset=source_offset,
        )

        event_dto.additional_properties = d
        return event_dto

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
