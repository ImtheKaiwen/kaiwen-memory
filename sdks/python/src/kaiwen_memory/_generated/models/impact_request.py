from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.impact_update_fields import ImpactUpdateFields


T = TypeVar("T", bound="ImpactRequest")


@_attrs_define
class ImpactRequest:
    """
    Attributes:
        proposal (str): `update`, `archive`, `revert`, `revalidate` or `revert_commit`.
        commit (None | str | Unset): For `revert_commit`: the commit reference.
        confirm (bool | Unset):
        expected_revision (int | None | Unset): The revision the change would be based on (all proposals except
            `revert_commit`).
        to_revision (int | None | Unset): For `revert`.
        update (ImpactUpdateFields | None | Unset):
    """

    proposal: str
    commit: None | str | Unset = UNSET
    confirm: bool | Unset = UNSET
    expected_revision: int | None | Unset = UNSET
    to_revision: int | None | Unset = UNSET
    update: ImpactUpdateFields | None | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        from ..models.impact_update_fields import ImpactUpdateFields

        proposal = self.proposal

        commit: None | str | Unset
        if isinstance(self.commit, Unset):
            commit = UNSET
        else:
            commit = self.commit

        confirm = self.confirm

        expected_revision: int | None | Unset
        if isinstance(self.expected_revision, Unset):
            expected_revision = UNSET
        else:
            expected_revision = self.expected_revision

        to_revision: int | None | Unset
        if isinstance(self.to_revision, Unset):
            to_revision = UNSET
        else:
            to_revision = self.to_revision

        update: dict[str, Any] | None | Unset
        if isinstance(self.update, Unset):
            update = UNSET
        elif isinstance(self.update, ImpactUpdateFields):
            update = self.update.to_dict()
        else:
            update = self.update

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "proposal": proposal,
            }
        )
        if commit is not UNSET:
            field_dict["commit"] = commit
        if confirm is not UNSET:
            field_dict["confirm"] = confirm
        if expected_revision is not UNSET:
            field_dict["expected_revision"] = expected_revision
        if to_revision is not UNSET:
            field_dict["to_revision"] = to_revision
        if update is not UNSET:
            field_dict["update"] = update

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.impact_update_fields import ImpactUpdateFields

        d = dict(src_dict)
        proposal = d.pop("proposal")

        def _parse_commit(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        commit = _parse_commit(d.pop("commit", UNSET))

        confirm = d.pop("confirm", UNSET)

        def _parse_expected_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        expected_revision = _parse_expected_revision(d.pop("expected_revision", UNSET))

        def _parse_to_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        to_revision = _parse_to_revision(d.pop("to_revision", UNSET))

        def _parse_update(data: object) -> ImpactUpdateFields | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                update_type_1 = ImpactUpdateFields.from_dict(data)

                return update_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(ImpactUpdateFields | None | Unset, data)

        update = _parse_update(d.pop("update", UNSET))

        impact_request = cls(
            proposal=proposal,
            commit=commit,
            confirm=confirm,
            expected_revision=expected_revision,
            to_revision=to_revision,
            update=update,
        )

        return impact_request
