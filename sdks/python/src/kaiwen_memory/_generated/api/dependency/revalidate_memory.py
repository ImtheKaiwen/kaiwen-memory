from http import HTTPStatus
from typing import Any
from urllib.parse import quote

import httpx2

from ... import errors
from ...client import AuthenticatedClient, Client
from ...models.error_body import ErrorBody
from ...models.memory_write_response import MemoryWriteResponse
from ...models.revalidate_request import RevalidateRequest
from ...types import UNSET, Response, Unset


def _get_kwargs(
    workspace_id: str,
    memory_id: str,
    *,
    body: RevalidateRequest,
    idempotency_key: None | str | Unset = UNSET,
) -> dict[str, Any]:
    headers: dict[str, Any] = {}
    if not isinstance(idempotency_key, Unset):
        headers["Idempotency-Key"] = idempotency_key

    _kwargs: dict[str, Any] = {
        "method": "post",
        "url": "/v1/workspaces/{workspace_id}/memories/{memory_id}/revalidate".format(
            workspace_id=quote(str(workspace_id), safe=""),
            memory_id=quote(str(memory_id), safe=""),
        ),
    }

    _kwargs["json"] = body.to_dict()

    headers["Content-Type"] = "application/json"

    _kwargs["headers"] = headers
    return _kwargs


def _parse_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> ErrorBody | MemoryWriteResponse | None:
    if response.status_code == 200:
        response_200 = MemoryWriteResponse.from_dict(response.json())

        return response_200

    if response.status_code == 400:
        response_400 = ErrorBody.from_dict(response.json())

        return response_400

    if response.status_code == 401:
        response_401 = ErrorBody.from_dict(response.json())

        return response_401

    if response.status_code == 403:
        response_403 = ErrorBody.from_dict(response.json())

        return response_403

    if response.status_code == 404:
        response_404 = ErrorBody.from_dict(response.json())

        return response_404

    if response.status_code == 409:
        response_409 = ErrorBody.from_dict(response.json())

        return response_409

    if response.status_code == 422:
        response_422 = ErrorBody.from_dict(response.json())

        return response_422

    if response.status_code == 429:
        response_429 = ErrorBody.from_dict(response.json())

        return response_429

    if response.status_code == 503:
        response_503 = ErrorBody.from_dict(response.json())

        return response_503

    if response.status_code == 504:
        response_504 = ErrorBody.from_dict(response.json())

        return response_504

    if client.raise_on_unexpected_status:
        raise errors.UnexpectedStatus(response.status_code, response.content)
    else:
        return None


def _build_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> Response[ErrorBody | MemoryWriteResponse]:
    return Response(
        status_code=HTTPStatus(response.status_code),
        content=response.content,
        headers=response.headers,
        parsed=_parse_response(client=client, response=response),
    )


def sync_detailed(
    workspace_id: str,
    memory_id: str,
    *,
    client: AuthenticatedClient,
    body: RevalidateRequest,
    idempotency_key: None | str | Unset = UNSET,
) -> Response[ErrorBody | MemoryWriteResponse]:
    """Confirm that a needs_review memory is still correct: new revision, review marks cleared,
    dependencies rebound; refused while a support is not valid. Supports Idempotency-Key.

    Args:
        workspace_id (str):
        memory_id (str):
        idempotency_key (None | str | Unset):
        body (RevalidateRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | MemoryWriteResponse]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        memory_id=memory_id,
        body=body,
        idempotency_key=idempotency_key,
    )

    response = client.get_httpx_client().request(
        **kwargs,
    )

    return _build_response(client=client, response=response)


def sync(
    workspace_id: str,
    memory_id: str,
    *,
    client: AuthenticatedClient,
    body: RevalidateRequest,
    idempotency_key: None | str | Unset = UNSET,
) -> ErrorBody | MemoryWriteResponse | None:
    """Confirm that a needs_review memory is still correct: new revision, review marks cleared,
    dependencies rebound; refused while a support is not valid. Supports Idempotency-Key.

    Args:
        workspace_id (str):
        memory_id (str):
        idempotency_key (None | str | Unset):
        body (RevalidateRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | MemoryWriteResponse
    """

    return sync_detailed(
        workspace_id=workspace_id,
        memory_id=memory_id,
        client=client,
        body=body,
        idempotency_key=idempotency_key,
    ).parsed


async def asyncio_detailed(
    workspace_id: str,
    memory_id: str,
    *,
    client: AuthenticatedClient,
    body: RevalidateRequest,
    idempotency_key: None | str | Unset = UNSET,
) -> Response[ErrorBody | MemoryWriteResponse]:
    """Confirm that a needs_review memory is still correct: new revision, review marks cleared,
    dependencies rebound; refused while a support is not valid. Supports Idempotency-Key.

    Args:
        workspace_id (str):
        memory_id (str):
        idempotency_key (None | str | Unset):
        body (RevalidateRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | MemoryWriteResponse]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        memory_id=memory_id,
        body=body,
        idempotency_key=idempotency_key,
    )

    response = await client.get_async_httpx_client().request(**kwargs)

    return _build_response(client=client, response=response)


async def asyncio(
    workspace_id: str,
    memory_id: str,
    *,
    client: AuthenticatedClient,
    body: RevalidateRequest,
    idempotency_key: None | str | Unset = UNSET,
) -> ErrorBody | MemoryWriteResponse | None:
    """Confirm that a needs_review memory is still correct: new revision, review marks cleared,
    dependencies rebound; refused while a support is not valid. Supports Idempotency-Key.

    Args:
        workspace_id (str):
        memory_id (str):
        idempotency_key (None | str | Unset):
        body (RevalidateRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | MemoryWriteResponse
    """

    return (
        await asyncio_detailed(
            workspace_id=workspace_id,
            memory_id=memory_id,
            client=client,
            body=body,
            idempotency_key=idempotency_key,
        )
    ).parsed
