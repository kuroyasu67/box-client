//! ファイルに関するAPI

use garde::Validate;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

// ドキュメントのリンクとテストだけが参照する。
#[cfg(any(doc, test))]
use crate::BoxClientError;
use crate::{
    BoxClient, BoxClientResult, FileId, FileVersion, FileVersionId, FolderId, FolderItem,
    Idempotency, ItemStatus, MoveDestination, PathCollection, UserMini,
    api::types::{
        DeleteItemOptions, MAX_NAME_CHARS, MoveBody, MoveParent, ParentFolder, RenameBody,
        SetDescriptionBody, UpdateItemOptions, update_item_request, validate_optional_item_name,
        validated,
    },
    api::updates::{
        CollectionBody, Nullable, NullableBody, SharedLinkBody, SharedLinkSettings,
        collections_body, validate_common_attributes,
    },
    request::ApiRequest,
};

/// ファイルのロック
///
/// 将来フィールドを追加しても利用者のコードが壊れないように、`#[non_exhaustive]`を付けている。
/// そのため、クレートの外では構造体リテラルで作成できない。[`Default`]で作成し、`with_*`メソッドで値を設定する。
///
/// ロックしたファイルは、ロックしたユーザー以外が移動、名前の変更などの変更ができない。
///
/// # Examples
///
/// ```
/// use box_client::FileLock;
///
/// let lock = FileLock::default().with_is_download_prevented(true);
/// assert_eq!(lock.is_download_prevented, Some(true));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileLock {
    /// ロックを解除する日時
    ///
    /// `None`の場合、ロックは自動で解除されない。
    pub expires_at: Option<OffsetDateTime>,

    /// ロックの間、ファイルのダウンロードを禁止するかどうか
    pub is_download_prevented: Option<bool>,
}

impl FileLock {
    /// ロックを解除する日時を設定する。
    #[must_use]
    pub fn with_expires_at(mut self, expires_at: OffsetDateTime) -> Self {
        self.expires_at = Some(expires_at);
        self
    }

    /// ロックの間、ファイルのダウンロードを禁止するかどうかを設定する。
    #[must_use]
    pub fn with_is_download_prevented(mut self, is_download_prevented: bool) -> Self {
        self.is_download_prevented = Some(is_download_prevented);
        self
    }
}

/// ファイルをダウンロードできるユーザーの範囲
///
/// コラボレーションの役割によるダウンロードの権限より優先される。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileDownloadPermission {
    /// すべてのユーザー
    Open,

    /// エンタープライズのユーザー
    ///
    /// 外部のビューアーおよび編集者は、ファイルをダウンロードできなくなる。
    Company,
}

impl FileDownloadPermission {
    /// リクエストボディに指定する文字列を返す。
    fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Company => "company",
        }
    }
}

/// ファイルの更新で変更する属性
///
/// `None`の属性は送信せず、BOXは変更しない。
///
/// 将来フィールドを追加しても利用者のコードが壊れないように、`#[non_exhaustive]`を付けている。
/// そのため、クレートの外では構造体リテラルで作成できない。[`Default`]で作成し、`with_*`メソッドで値を設定する。
///
/// # Examples
///
/// ```
/// use box_client::{FileLock, FileUpdate};
///
/// let update = FileUpdate::default()
///     .with_name("report-final.pdf")
///     .with_lock(FileLock::default().with_is_download_prevented(true));
/// assert_eq!(update.name, Some("report-final.pdf"));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileUpdate<'a> {
    /// 新しいファイル名
    pub name: Option<&'a str>,

    /// ファイルの説明
    ///
    /// [`MAX_DESCRIPTION_CHARS`](crate::MAX_DESCRIPTION_CHARS)文字以下で指定する。空文字列を指定すると、説明を削除する。
    pub description: Option<&'a str>,

    /// 移動先
    pub parent: Option<&'a MoveDestination>,

    /// 共有リンク
    ///
    /// [`Nullable::Value`]を指定すると、共有リンクを作成または更新する。[`Nullable::Null`]を指定すると、共有リンクを削除する。
    pub shared_link: Option<Nullable<SharedLinkSettings<'a>>>,

    /// ロック
    ///
    /// [`Nullable::Value`]を指定すると、ファイルをロックする。[`Nullable::Null`]を指定すると、ロックを解除する。
    pub lock: Option<Nullable<FileLock>>,

    /// リテンションポリシーによる保持の期限
    ///
    /// BOXは、保持の期限を一度設定すると、短くすることを受け付けない。
    pub disposition_at: Option<OffsetDateTime>,

    /// ファイルをダウンロードできるユーザーの範囲
    pub can_download: Option<FileDownloadPermission>,

    /// タグ
    ///
    /// 指定したタグで、既存のタグ全体を置き換える。1個以上[`MAX_TAGS`](crate::MAX_TAGS)個以下で指定する。
    /// タグを追加または削除する場合は、現在のタグを取得してから、変更後のすべてのタグを指定する。
    pub tags: Option<&'a [&'a str]>,

    /// ファイルを追加するコレクションのID
    ///
    /// BOXは、お気に入り（`favorites`）のコレクションだけを受け付ける。
    /// 空のスライスを指定すると、ファイルをすべてのコレクションから外す。
    pub collections: Option<&'a [&'a str]>,
}

impl<'a> FileUpdate<'a> {
    /// 新しいファイル名を設定する。
    #[must_use]
    pub fn with_name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// ファイルの説明を設定する。
    #[must_use]
    pub fn with_description(mut self, description: &'a str) -> Self {
        self.description = Some(description);
        self
    }

    /// 移動先を設定する。
    #[must_use]
    pub fn with_parent(mut self, parent: &'a MoveDestination) -> Self {
        self.parent = Some(parent);
        self
    }

    /// 共有リンクを作成または更新する。
    #[must_use]
    pub fn with_shared_link(mut self, shared_link: SharedLinkSettings<'a>) -> Self {
        self.shared_link = Some(Nullable::Value(shared_link));
        self
    }

    /// 共有リンクを削除する。
    #[must_use]
    pub fn with_shared_link_removed(mut self) -> Self {
        self.shared_link = Some(Nullable::Null);
        self
    }

    /// ファイルをロックする。
    #[must_use]
    pub fn with_lock(mut self, lock: FileLock) -> Self {
        self.lock = Some(Nullable::Value(lock));
        self
    }

    /// ファイルのロックを解除する。
    #[must_use]
    pub fn with_lock_removed(mut self) -> Self {
        self.lock = Some(Nullable::Null);
        self
    }

    /// リテンションポリシーによる保持の期限を設定する。
    #[must_use]
    pub fn with_disposition_at(mut self, disposition_at: OffsetDateTime) -> Self {
        self.disposition_at = Some(disposition_at);
        self
    }

    /// ファイルをダウンロードできるユーザーの範囲を設定する。
    #[must_use]
    pub fn with_can_download(mut self, can_download: FileDownloadPermission) -> Self {
        self.can_download = Some(can_download);
        self
    }

    /// タグを設定する。
    #[must_use]
    pub fn with_tags(mut self, tags: &'a [&'a str]) -> Self {
        self.tags = Some(tags);
        self
    }

    /// ファイルを追加するコレクションのIDを設定する。
    #[must_use]
    pub fn with_collections(mut self, collections: &'a [&'a str]) -> Self {
        self.collections = Some(collections);
        self
    }
}

/// ファイルの更新リクエストのボディ
///
/// 共有リンクのパスワードを含みうるため、`Debug`を実装しない。
#[derive(Serialize)]
struct UpdateFileBody<'a> {
    /// 新しいファイル名
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,

    /// ファイルの説明
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,

    /// 移動先の親フォルダ
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<MoveParent<'a>>,

    /// 共有リンク
    #[serde(skip_serializing_if = "Option::is_none")]
    shared_link: Option<NullableBody<SharedLinkBody<'a>>>,

    /// ロック
    #[serde(skip_serializing_if = "Option::is_none")]
    lock: Option<NullableBody<FileLockBody>>,

    /// リテンションポリシーによる保持の期限
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    disposition_at: Option<OffsetDateTime>,

    /// ファイルの権限
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<FilePermissionsBody>,

    /// タグ
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<&'a [&'a str]>,

    /// コレクション
    #[serde(skip_serializing_if = "Option::is_none")]
    collections: Option<Vec<CollectionBody<'a>>>,
}

/// ファイルのロックのリクエストボディ
#[derive(Debug, Serialize)]
struct FileLockBody {
    /// ロックの種類。BOXは`lock`だけを受け付ける。
    access: &'static str,

    /// ロックを解除する日時
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    expires_at: Option<OffsetDateTime>,

    /// ロックの間、ファイルのダウンロードを禁止するかどうか
    #[serde(skip_serializing_if = "Option::is_none")]
    is_download_prevented: Option<bool>,
}

/// ファイルの権限のリクエストボディ
#[derive(Debug, Serialize)]
struct FilePermissionsBody {
    /// ファイルをダウンロードできるユーザーの範囲
    can_download: &'static str,
}

impl<'a> UpdateFileBody<'a> {
    /// 変更する属性からボディを作成して検証する。
    ///
    /// # Errors
    ///
    /// 移動先のユーザーIDが空文字列の場合、またはタグの数が範囲外の場合は、[`BoxClientError::InvalidArgument`]を返す。
    /// ファイル名をBOXが拒否する場合、または説明が長すぎる場合は、[`BoxClientError::InvalidRequestBody`]を返す。
    fn new(update: &FileUpdate<'a>) -> BoxClientResult<Self> {
        validate_common_attributes(update.name, update.description, update.tags)?;

        Ok(Self {
            name: update.name,
            description: update.description,
            parent: update.parent.map(MoveParent::new).transpose()?,
            shared_link: update
                .shared_link
                .map(|shared_link| shared_link.to_body(SharedLinkBody::new)),
            lock: update.lock.map(|lock| {
                lock.to_body(|lock| FileLockBody {
                    access: "lock",
                    expires_at: lock.expires_at,
                    is_download_prevented: lock.is_download_prevented,
                })
            }),
            disposition_at: update.disposition_at,
            permissions: update.can_download.map(|can_download| FilePermissionsBody {
                can_download: can_download.as_str(),
            }),
            tags: update.tags,
            collections: collections_body(update.collections),
        })
    }
}

/// ファイル情報
///
/// フォルダ情報と同様に、BOXがnullを返したり省略したりしても取得を失敗させないため、
/// IDおよび名前以外の属性を`Option`で受け取る。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct File {
    /// ファイルID
    pub id: FileId,

    /// ファイルのバージョンを識別する`ETag`
    pub etag: Option<String>,

    /// ファイルの変更を識別するシーケンスID
    pub sequence_id: Option<String>,

    /// ファイル名
    pub name: String,

    /// ファイルの内容のSHA-1ハッシュ値
    pub sha1: Option<String>,

    /// ファイルの現在のバージョン
    pub file_version: Option<FileVersion>,

    /// ファイルの説明
    pub description: Option<String>,

    /// ファイルのバイト数
    pub size: Option<u64>,

    /// ルートフォルダからこのファイルの親フォルダまでのパス
    pub path_collection: Option<PathCollection>,

    /// BOX上でファイルを作成した日時
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_at: Option<OffsetDateTime>,

    /// BOX上でファイルを最後に更新した日時
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub modified_at: Option<OffsetDateTime>,

    /// ファイルをゴミ箱に移動した日時
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub trashed_at: Option<OffsetDateTime>,

    /// ゴミ箱に移動したファイルを完全に削除する予定の日時
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub purged_at: Option<OffsetDateTime>,

    /// ファイルの内容を作成した日時
    ///
    /// アップロードしたクライアントが指定した日時であり、BOX上での作成日時と異なる場合がある。
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub content_created_at: Option<OffsetDateTime>,

    /// ファイルの内容を最後に更新した日時
    ///
    /// アップロードしたクライアントが指定した日時であり、BOX上での更新日時と異なる場合がある。
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub content_modified_at: Option<OffsetDateTime>,

    /// ファイルを作成したユーザー
    pub created_by: Option<UserMini>,

    /// ファイルを最後に更新したユーザー
    pub modified_by: Option<UserMini>,

    /// ファイルを所有するユーザー
    pub owned_by: Option<UserMini>,

    /// 親フォルダ
    pub parent: Option<FolderItem>,

    /// ファイルの状態
    pub item_status: Option<ItemStatus>,
}

/// ファイルのコピーのオプション
///
/// 将来フィールドを追加しても利用者のコードが壊れないように、`#[non_exhaustive]`を付けている。
/// そのため、クレートの外では構造体リテラルで作成できない。[`Default`]で作成し、`with_*`メソッドで値を設定する。
///
/// # Examples
///
/// ```
/// use box_client::{CopyFileOptions, FileVersionId};
///
/// let version_id = FileVersionId::new("67890");
/// let options = CopyFileOptions::default()
///     .with_name("Contract (copy).pdf")
///     .with_version(&version_id);
/// assert_eq!(options.name, Some("Contract (copy).pdf"));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CopyFileOptions<'a> {
    /// コピーしたファイルの名前
    ///
    /// `None`の場合、BOXはコピー元のファイルと同じ名前を付ける。
    pub name: Option<&'a str>,

    /// コピーするバージョンのID
    ///
    /// `None`の場合、BOXはファイルの現在のバージョンをコピーする。
    pub version: Option<&'a FileVersionId>,
}

impl<'a> CopyFileOptions<'a> {
    /// コピーしたファイルの名前を設定する。
    #[must_use]
    pub fn with_name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// コピーするバージョンのIDを設定する。
    #[must_use]
    pub fn with_version(mut self, version: &'a FileVersionId) -> Self {
        self.version = Some(version);
        self
    }
}

/// ファイルコピーリクエストのボディ
#[derive(Debug, Clone, Serialize, Validate)]
struct CopyFileBody<'a> {
    /// コピー先の親フォルダ
    #[garde(skip)]
    parent: ParentFolder<'a>,

    /// コピーしたファイルの名前
    ///
    /// `None`の場合は送信せず、BOXはコピー元のファイルと同じ名前を付ける。
    /// `garde`は`None`の場合に`length`を検証しない。
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS), custom(validate_optional_item_name))]
    name: Option<&'a str>,

    /// コピーするバージョンのID
    ///
    /// `None`の場合は送信せず、BOXはファイルの現在のバージョンをコピーする。
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(skip)]
    version: Option<&'a FileVersionId>,
}

impl<'a> CopyFileBody<'a> {
    /// ボディを作成して検証する。
    ///
    /// # Errors
    ///
    /// ファイル名をBOXが拒否する場合は、[`BoxClientError::InvalidRequestBody`]を返す。
    fn new(parent_id: &'a FolderId, options: &CopyFileOptions<'a>) -> BoxClientResult<Self> {
        validated(Self {
            parent: ParentFolder::new(parent_id),
            name: options.name,
            version: options.version,
        })
    }
}

impl BoxClient {
    /// ファイル情報を取得する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 情報を取得するファイルのID
    ///
    /// # Errors
    ///
    /// ファイルが存在しない場合、またはファイルにアクセスする権限がない場合は、
    /// [`BoxClientError::Api`]を返す。
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    pub async fn file_information(&self, file_id: &FileId) -> BoxClientResult<File> {
        self.send_json(ApiRequest::get(["files", file_id.as_ref()]))
            .await
    }

    /// ファイルを別のフォルダへコピーする。
    ///
    /// HTTPメソッドがPOSTであるため、冪等でないリクエストとして送信する。
    /// 5xxまたはタイムアウトの後に再送すると、BOXがコピーを完了していた場合は、同じ名前の項目がコピー先に存在するため、
    /// 409（`item_name_in_use`）を受け取る。
    /// その結果、コピーに成功したにもかかわらず、エラーを返すおそれがあるためである。
    /// したがって、429、エラーコードが`operation_blocked_temporary`の409および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: コピーするファイルのID
    /// - `parent_id`: コピー先の親フォルダのID。ルートフォルダへコピーする場合は[`FolderId::root`]を指定する。
    /// - `options`: コピーしたファイルの名前、およびコピーするバージョンのオプション
    ///
    /// # Errors
    ///
    /// `options.name`をBOXが拒否する場合は、リクエストを送信せずに[`BoxClientError::InvalidRequestBody`]を返す。
    /// BOXは使用できない文字を取り除いて受け付けるが、意図しない名前でコピーしないように、クライアントで拒否する。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。主なステータスは次のとおり。
    ///
    /// - 400: パラメーターが不足している、または不正である。
    /// - 403: ファイルをコピーする権限がない、または情報バリアがコピーを禁止している。
    /// - 404: コピー元のファイルまたはコピー先の親フォルダが存在しない、またはアクセスする権限がない。
    /// - 409: 同じ名前の項目がコピー先の親フォルダに存在する（`item_name_in_use`）。
    ///   または、移動、コピーなど、他の操作がコピー元またはコピー先のフォルダをロックしている（`operation_blocked_temporary`）。
    ///   後者の場合、クライアントは再試行設定に従って再試行し、再試行回数の上限に達してもロックが解除されない場合に
    ///   このエラーを返す。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXがファイルをコピーした可能性がある。
    /// したがって、[`BoxClient::list_items_in_folder`]でコピー先の親フォルダを確認する。
    pub async fn copy_file(
        &self,
        file_id: &FileId,
        parent_id: &FolderId,
        options: &CopyFileOptions<'_>,
    ) -> BoxClientResult<File> {
        let body = CopyFileBody::new(parent_id, options)?;
        let request = ApiRequest::post(["files", file_id.as_ref(), "copy"]).json(&body)?;

        let file: File = self.send_json(request).await?;

        tracing::debug!(
            file_id = file_id.as_ref(),
            parent_id = parent_id.as_ref(),
            copied_file_id = file.id.as_ref(),
            "copied file"
        );

        Ok(file)
    }

    /// ファイルの情報を更新する。
    ///
    /// BOXのファイルの更新API（`PUT /files/{file_id}`）が受け付けるすべての属性を、`update`で指定できる。
    /// `update`で指定した属性だけを送信し、BOXは指定しない属性を変更しない。
    /// 名前の変更、説明の設定または移動だけを行う場合は、[`BoxClient::rename_file`]、
    /// [`BoxClient::set_file_description`]または[`BoxClient::move_file`]も使用できる。
    ///
    /// [`BoxClient::rename_file`]と同様に、HTTPメソッドがPUTであっても冪等でないリクエストとして送信し、
    /// 429、エラーコードが`operation_blocked_temporary`の409および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 更新するファイルのID
    /// - `update`: 変更する属性
    /// - `options`: `ETag`のオプション
    ///
    /// # Errors
    ///
    /// `update.parent`のユーザーIDが空文字列の場合、またはタグの数が1以上[`MAX_TAGS`](crate::MAX_TAGS)以下でない場合は、
    /// リクエストを送信せずに[`BoxClientError::InvalidArgument`]を返す。
    /// ファイル名をBOXが拒否する場合、または説明が[`MAX_DESCRIPTION_CHARS`](crate::MAX_DESCRIPTION_CHARS)文字より長い場合は、
    /// リクエストを送信せずに[`BoxClientError::InvalidRequestBody`]を返す。
    /// `options.etag`に使用できない文字が含まれる場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidHeaderValue`]を返す。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。主なステータスは次のとおり。
    ///
    /// - 400: 保持の期限が、リテンションポリシーの最大の保持期間を超える。
    /// - 403: 移動先のフォルダにアクセスする権限がない、保持の期限を短くしようとした、
    ///   または情報バリアが操作を禁止している。
    /// - 404: ファイルが存在しない、またはファイルにアクセスする権限がない。
    /// - 409: 同じ名前の項目が親フォルダに存在する（`item_name_in_use`）。
    ///   または、他の操作がファイルをロックしている（`operation_blocked_temporary`）。
    ///   後者の場合、クライアントは再試行設定に従って再試行し、再試行回数の上限に達してもロックが解除されない場合に
    ///   このエラーを返す。
    /// - 412: `options.etag`がファイルの現在の`ETag`と一致しない。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXがファイルを更新した可能性がある。
    /// したがって、[`BoxClient::file_information`]でファイルの状態を確認する。
    pub async fn update_file(
        &self,
        file_id: &FileId,
        update: &FileUpdate<'_>,
        options: &UpdateItemOptions<'_>,
    ) -> BoxClientResult<File> {
        let body = UpdateFileBody::new(update)?;
        let request = update_item_request("files", file_id.as_ref(), &body, options.etag)?;

        let file = self.send_json(request).await?;

        tracing::debug!(file_id = file_id.as_ref(), "updated file");

        Ok(file)
    }

    /// ファイル名を変更する。
    ///
    /// BOXクライアントは、冪等なリクエストであれば、5xxを受け取った場合、またはタイムアウトした場合に、同じリクエストを再送して再試行する。
    /// しかし、これらの場合は、BOXがファイル名の変更を完了している可能性がある。
    /// `options.etag`を指定した場合は、名前の変更によって`ETag`が変わるため、再送すると412を受け取る。
    /// その結果、変更に成功したにもかかわらず、変更に失敗したと誤って判断するおそれがある。
    /// したがって、[`BoxClient::rename_folder`]と同様に、HTTPメソッドがPUTであっても冪等でないリクエストとして送信し、
    /// 429、エラーコードが`operation_blocked_temporary`の409および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 名前を変更するファイルのID
    /// - `name`: 新しいファイル名
    /// - `options`: `ETag`のオプション
    ///
    /// # Errors
    ///
    /// ファイル名をBOXが拒否する場合は、リクエストを送信せずに[`BoxClientError::InvalidRequestBody`]を返す。
    /// `options.etag`に使用できない文字が含まれる場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidHeaderValue`]を返す。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。主なステータスは次のとおり。
    ///
    /// - 403: ファイルを操作する権限がない。
    /// - 404: ファイルが存在しない、またはファイルにアクセスする権限がない。
    /// - 409: 同じ名前の項目が親フォルダに存在する（`item_name_in_use`）。
    ///   または、他の操作がファイルをロックしている（`operation_blocked_temporary`）。
    ///   後者の場合、クライアントは再試行設定に従って再試行し、再試行回数の上限に達してもロックが解除されない場合に
    ///   このエラーを返す。
    /// - 412: `options.etag`がファイルの現在の`ETag`と一致しない。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXがファイル名を変更した可能性がある。
    /// したがって、[`BoxClient::file_information`]でファイル名を確認する。
    pub async fn rename_file(
        &self,
        file_id: &FileId,
        name: &str,
        options: &UpdateItemOptions<'_>,
    ) -> BoxClientResult<File> {
        let body = RenameBody::new(name)?;
        let request = update_item_request("files", file_id.as_ref(), &body, options.etag)?;

        let file: File = self.send_json(request).await?;

        tracing::debug!(file_id = file_id.as_ref(), name = file.name, "renamed file");

        Ok(file)
    }

    /// ファイルの説明を設定する。
    ///
    /// 説明を削除する場合は、`description`に空文字列を指定する。
    ///
    /// BOXクライアントは、冪等なリクエストであれば、5xxを受け取った場合、またはタイムアウトした場合に、同じリクエストを再送して再試行する。
    /// しかし、これらの場合は、BOXが説明の設定を完了している可能性がある。
    /// `options.etag`を指定した場合は、説明の設定によって`ETag`が変わるため、再送すると412を受け取る。
    /// その結果、設定に成功したにもかかわらず、設定に失敗したと誤って判断するおそれがある。
    /// したがって、[`BoxClient::set_folder_description`]と同様に、HTTPメソッドがPUTであっても
    /// 冪等でないリクエストとして送信し、
    /// 429、エラーコードが`operation_blocked_temporary`の409および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 説明を設定するファイルのID
    /// - `description`: ファイルの説明。[`MAX_DESCRIPTION_CHARS`](crate::MAX_DESCRIPTION_CHARS)文字以下で指定する。
    /// - `options`: `ETag`のオプション
    ///
    /// # Errors
    ///
    /// 説明が[`MAX_DESCRIPTION_CHARS`](crate::MAX_DESCRIPTION_CHARS)文字より長い場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidRequestBody`]を返す。
    /// `options.etag`に使用できない文字が含まれる場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidHeaderValue`]を返す。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。主なステータスは次のとおり。
    ///
    /// - 403: ファイルを操作する権限がない。
    /// - 404: ファイルが存在しない、またはファイルにアクセスする権限がない。
    /// - 412: `options.etag`がファイルの現在の`ETag`と一致しない。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXが説明を設定した可能性がある。
    /// したがって、[`BoxClient::file_information`]でファイルの説明を確認する。
    pub async fn set_file_description(
        &self,
        file_id: &FileId,
        description: &str,
        options: &UpdateItemOptions<'_>,
    ) -> BoxClientResult<File> {
        let body = SetDescriptionBody::new(description)?;
        let request = update_item_request("files", file_id.as_ref(), &body, options.etag)?;

        let file = self.send_json(request).await?;

        tracing::debug!(file_id = file_id.as_ref(), "set file description");

        Ok(file)
    }

    /// ファイルを別のフォルダへ移動する。
    ///
    /// BOXクライアントは、冪等なリクエストであれば、5xxを受け取った場合、またはタイムアウトした場合に、同じリクエストを再送して再試行する。
    /// しかし、これらの場合は、BOXがファイルの移動を完了している可能性がある。
    /// `options.etag`を指定した場合は、移動によって`ETag`が変わるため、再送すると412を受け取る。
    /// その結果、移動に成功したにもかかわらず、移動に失敗したと誤って判断するおそれがある。
    /// したがって、[`BoxClient::move_folder`]と同様に、HTTPメソッドがPUTであっても冪等でないリクエストとして送信し、
    /// 429、エラーコードが`operation_blocked_temporary`の409および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 移動するファイルのID
    /// - `destination`: 移動先。フォルダID、またはルートフォルダへ移動するユーザーのIDで指定する。
    /// - `options`: `ETag`のオプション
    ///
    /// # Errors
    ///
    /// `destination`のユーザーIDが空文字列の場合は、リクエストを送信せずに[`BoxClientError::InvalidArgument`]を返す。
    /// `options.etag`に使用できない文字が含まれる場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidHeaderValue`]を返す。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。主なステータスは次のとおり。
    ///
    /// - 403: 移動先のフォルダにアクセスする権限がない（`access_denied_insufficient_permissions`）。
    /// - 404: ファイルが存在しない、またはファイルにアクセスする権限がない。
    /// - 409: 同じ名前の項目が移動先のフォルダに存在する（`item_name_in_use`）。
    ///   または、他の操作がファイルをロックしている（`operation_blocked_temporary`）。
    ///   後者の場合、クライアントは再試行設定に従って再試行し、再試行回数の上限に達してもロックが解除されない場合に
    ///   このエラーを返す。
    /// - 412: `options.etag`がファイルの現在の`ETag`と一致しない。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXがファイルを移動した可能性がある。
    /// したがって、[`BoxClient::file_information`]でファイルの親フォルダを確認する。
    pub async fn move_file(
        &self,
        file_id: &FileId,
        destination: &MoveDestination,
        options: &UpdateItemOptions<'_>,
    ) -> BoxClientResult<File> {
        let body = MoveBody::new(destination)?;
        let request = update_item_request("files", file_id.as_ref(), &body, options.etag)?;

        let file = self.send_json(request).await?;

        tracing::debug!(file_id = file_id.as_ref(), ?destination, "moved file");

        Ok(file)
    }

    /// ファイルを削除する。
    ///
    /// BOXは、エンタープライズの設定に従って、ファイルをゴミ箱に移動するか、完全に削除する。
    ///
    /// BOXクライアントは、冪等なリクエストであれば、5xxを受け取った場合、またはタイムアウトした場合に、同じリクエストを再送して再試行する。
    /// しかし、これらの場合は、BOXがファイルの削除を完了している可能性がある。
    /// BOXは削除済みのファイルに対して404を返すため、BOXが削除した後にリクエストを再送すると、
    /// 削除に成功したにもかかわらず、削除に失敗したと誤って判断するおそれがある。
    /// したがって、HTTPメソッドがDELETEであっても冪等でないリクエストとして送信し、
    /// BOXがリクエストを処理していないことが明らかな429、エラーコードが`operation_blocked_temporary`の409
    /// および接続エラーの後にのみ再試行する。
    ///
    /// # Arguments
    ///
    /// - `file_id`: 削除するファイルのID
    /// - `options`: `ETag`のオプション。`ETag`を指定した場合は`If-Match`ヘッダーで送信し、
    ///   ファイルが`ETag`の取得後に変更されていると、BOXはファイルを削除せずに412を返す。
    ///
    /// # Errors
    ///
    /// `options.etag`に使用できない文字が含まれる場合は、リクエストを送信せずに
    /// [`BoxClientError::InvalidHeaderValue`]を返す。
    /// BOXがエラーレスポンスを返した場合は、[`BoxClientError::Api`]を返す。
    /// 主なステータスは次のとおり。
    ///
    /// - 404: ファイルが存在しない、ファイルが削除済みである、またはファイルにアクセスする権限がない。
    /// - 412: `options.etag`がファイルの現在の`ETag`と一致しない。ファイルが`ETag`の取得後に変更されている。
    ///
    /// 再試行できないエラーが発生した場合、または再試行回数の上限に達した場合はエラーを返す。
    /// 5xxまたはタイムアウトでエラーを返した場合は、BOXがファイルを削除した可能性があるため、
    /// [`BoxClient::file_information`]でファイルの状態を確認する。
    pub async fn delete_file(
        &self,
        file_id: &FileId,
        options: &DeleteItemOptions<'_>,
    ) -> BoxClientResult<()> {
        let request = ApiRequest::delete(["files", file_id.as_ref()])
            .idempotency(Idempotency::NonIdempotent)
            .if_match(options.etag)?;

        self.send_empty(request).await?;

        tracing::debug!(file_id = file_id.as_ref(), "deleted file");

        Ok(())
    }
}

#[cfg(test)]
mod test_file {
    use serde_json::json;
    use time::macros::datetime;

    use super::*;
    use crate::{FileVersionId, FolderId};

    /// 日時をRFC 3339形式で解析し、バージョン、パス、親フォルダおよびユーザーをデシリアライズすることを確認
    #[test]
    fn test_deserialize() -> anyhow::Result<()> {
        let user = json!({"type": "user", "id": "33224", "name": "Test User", "login": "user@example.com"});
        let file: File = serde_json::from_value(json!({
            "type": "file",
            "id": "12345",
            "etag": "1",
            "sequence_id": "3",
            "name": "Contract.pdf",
            "sha1": "85136c79cbf9fe36bb9d05d0639c70c265c18d37",
            "file_version": {
                "type": "file_version",
                "id": "67890",
                "sha1": "85136c79cbf9fe36bb9d05d0639c70c265c18d37",
            },
            "description": "Contract for the project",
            "size": 629_644,
            "path_collection": {
                "total_count": 2,
                "entries": [
                    {"type": "folder", "id": "0", "sequence_id": null, "etag": null, "name": "All Files"},
                    {"type": "folder", "id": "111", "sequence_id": "0", "etag": "0", "name": "Legal"},
                ],
            },
            "created_at": "2012-12-12T10:53:43-08:00",
            "modified_at": "2012-12-12T11:15:04+09:00",
            "trashed_at": null,
            "purged_at": null,
            "content_created_at": "2012-12-12T10:53:43Z",
            "content_modified_at": "2012-12-12T11:15:04Z",
            "created_by": user,
            "modified_by": user,
            "owned_by": user,
            "shared_link": null,
            "parent": {"type": "folder", "id": "111", "sequence_id": "0", "etag": "0", "name": "Legal"},
            "item_status": "active",
        }))?;

        let user = UserMini {
            id: crate::UserId::new("33224"),
            user_type: "user".to_owned(),
            name: Some("Test User".to_owned()),
            login: Some("user@example.com".to_owned()),
        };
        let legal = FolderItem {
            id: FolderId::new("111"),
            name: "Legal".to_owned(),
            etag: Some("0".to_owned()),
        };
        assert_eq!(
            file,
            File {
                id: FileId::new("12345"),
                etag: Some("1".to_owned()),
                sequence_id: Some("3".to_owned()),
                name: "Contract.pdf".to_owned(),
                sha1: Some("85136c79cbf9fe36bb9d05d0639c70c265c18d37".to_owned()),
                file_version: Some(FileVersion {
                    id: FileVersionId::new("67890"),
                    sha1: Some("85136c79cbf9fe36bb9d05d0639c70c265c18d37".to_owned()),
                    name: None,
                    size: None,
                    version_number: None,
                    created_at: None,
                    modified_at: None,
                    modified_by: None,
                    trashed_at: None,
                    trashed_by: None,
                    restored_at: None,
                    restored_by: None,
                    purged_at: None,
                    uploader_display_name: None,
                }),
                description: Some("Contract for the project".to_owned()),
                size: Some(629_644),
                path_collection: Some(PathCollection {
                    total_count: 2,
                    entries: vec![
                        FolderItem {
                            id: FolderId::root(),
                            name: "All Files".to_owned(),
                            etag: None,
                        },
                        legal.clone(),
                    ],
                }),
                created_at: Some(datetime!(2012-12-12 10:53:43 -08:00)),
                modified_at: Some(datetime!(2012-12-12 11:15:04 +09:00)),
                trashed_at: None,
                purged_at: None,
                content_created_at: Some(datetime!(2012-12-12 10:53:43 UTC)),
                content_modified_at: Some(datetime!(2012-12-12 11:15:04 UTC)),
                created_by: Some(user.clone()),
                modified_by: Some(user.clone()),
                owned_by: Some(user),
                parent: Some(legal),
                item_status: Some(ItemStatus::Active),
            }
        );

        Ok(())
    }

    /// IDおよび名前以外の属性が欠落しているファイルをデシリアライズすることを確認
    #[test]
    fn test_deserialize_minimal() -> anyhow::Result<()> {
        let file: File = serde_json::from_value(json!({
            "type": "file",
            "id": "12345",
            "name": "Contract.pdf",
        }))?;

        assert_eq!(file.id, FileId::new("12345"));
        assert_eq!(file.name, "Contract.pdf");
        assert_eq!(file.file_version, None);
        assert_eq!(file.created_at, None);
        assert_eq!(file.parent, None);

        Ok(())
    }

    /// RFC 3339形式でない日時の場合は、デシリアライズに失敗することを確認
    #[test]
    fn test_deserialize_invalid_datetime() {
        let result = serde_json::from_value::<File>(json!({
            "id": "12345",
            "name": "Contract.pdf",
            "modified_at": "2012/12/12 11:15:04",
        }));

        assert!(result.is_err(), "result: {result:?}");
    }
}

#[cfg(test)]
mod test_file_information {
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    use super::*;
    use crate::{
        BoxClientError, FolderId,
        test_support::{create_client, mount_token, not_found_response, short_retry},
    };

    /// `GET /files/{file_id}`を呼び出し、ファイル情報をデシリアライズすることを確認
    #[tokio::test]
    async fn test_file_information() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("GET"))
            .and(path("/2.0/files/12345"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type": "file",
                "id": "12345",
                "etag": "1",
                "name": "Contract.pdf",
                "size": 629_644,
                "parent": {"type": "folder", "id": "0", "etag": null, "name": "All Files"},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;

        let file = client.file_information(&FileId::new("12345")).await?;

        assert_eq!(file.id, FileId::new("12345"));
        assert_eq!(file.name, "Contract.pdf");
        assert_eq!(file.size, Some(629_644));
        assert_eq!(file.parent.map(|p| p.id), Some(FolderId::root()));

        Ok(())
    }

    /// ファイルが存在しない場合は、BOXのエラーレスポンスを返すことを確認
    #[tokio::test]
    async fn test_file_information_not_found() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("GET"))
            .and(path("/2.0/files/999"))
            .respond_with(not_found_response())
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;

        let result = client.file_information(&FileId::new("999")).await;

        assert!(
            matches!(&result, Err(BoxClientError::Api(e)) if e.status == 404),
            "result: {result:?}"
        );

        Ok(())
    }
}

#[cfg(test)]
mod test_copy_file {
    use rstest::rstest;
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_json, method, path},
    };

    use super::*;
    use crate::test_support::{
        assert_not_retried, create_client, mount_token, request_count, short_retry,
    };

    /// ファイルのコピーのAPIのパス
    const COPY_PATH: &str = "/2.0/files/12345/copy";

    /// コピーするバージョンのID
    const VERSION_ID: &str = "67890";

    /// コピー先の親フォルダと、指定した場合だけ名前とバージョンを送信し、コピーしたファイルを返すことを確認
    #[rstest]
    #[case::default(None, None, json!({"parent": {"id": "456"}}))]
    #[case::with_name(
        Some("Contract (copy).pdf"),
        None,
        json!({"parent": {"id": "456"}, "name": "Contract (copy).pdf"})
    )]
    #[case::with_version(
        None,
        Some(VERSION_ID),
        json!({"parent": {"id": "456"}, "version": VERSION_ID})
    )]
    #[tokio::test]
    async fn test_copy_file(
        #[case] name: Option<&'static str>,
        #[case] version: Option<&'static str>,
        #[case] expected_body: serde_json::Value,
    ) -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("POST"))
            .and(path(COPY_PATH))
            .and(body_json(expected_body))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "type": "file",
                "id": "99999",
                "etag": "0",
                "name": name.unwrap_or("Contract.pdf"),
                "parent": {"type": "folder", "id": "456", "etag": "0", "name": "Archive"},
            })))
            .expect(1)
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;
        let version = version.map(FileVersionId::new);
        let options = CopyFileOptions {
            name,
            version: version.as_ref(),
        };

        let file = client
            .copy_file(&FileId::new("12345"), &FolderId::new("456"), &options)
            .await?;

        assert_eq!(file.id, FileId::new("99999"));
        assert_eq!(file.parent.map(|p| p.id), Some(FolderId::new("456")));

        Ok(())
    }

    /// BOXが拒否する名前を指定した場合は、リクエストを送信せずにエラーを返すことを確認
    ///
    /// 使用できない文字の詳細な検証は、`validate_item_name`のテストで確認する。
    #[rstest]
    #[case::empty("")]
    #[case::too_long(&"あ".repeat(256))]
    #[case::invalid_char("a/b")]
    #[tokio::test]
    async fn test_copy_file_rejects_invalid_name(#[case] name: &str) -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        let client = create_client(&server, short_retry(0)).await?;
        let requests_before = request_count(&server).await;

        let result = client
            .copy_file(
                &FileId::new("12345"),
                &FolderId::new("456"),
                &CopyFileOptions::default().with_name(name),
            )
            .await;

        assert!(
            matches!(result, Err(BoxClientError::InvalidRequestBody(_))),
            "result: {result:?}"
        );
        assert_eq!(request_count(&server).await, requests_before);

        Ok(())
    }

    /// BOXのエラーレスポンスを、再試行せずにそのまま返すことを確認
    ///
    /// コピーは冪等でないため、5xxの後に再送すると、ファイルを重複してコピーするおそれがある。
    #[rstest]
    #[case::name_in_use(409)]
    #[case::internal_server_error(500)]
    #[case::service_unavailable(503)]
    #[tokio::test]
    async fn test_copy_file_error_is_not_retried(#[case] status: u16) -> anyhow::Result<()> {
        assert_not_retried("POST", COPY_PATH, status, async |client: &BoxClient| {
            client
                .copy_file(
                    &FileId::new("12345"),
                    &FolderId::new("456"),
                    &CopyFileOptions::default(),
                )
                .await
        })
        .await
    }
}

#[cfg(test)]
mod test_update_file {
    use rstest::rstest;
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_json, method, path},
    };

    use super::*;
    use crate::{
        FolderId, UserId,
        test_support::{
            assert_not_retried, create_client, if_match_headers, is_invalid_argument,
            is_invalid_request_body, mount_token, request_count, short_retry,
        },
    };

    /// ファイルのAPIのパス
    const FILE_PATH: &str = "/2.0/files/12345";

    /// ファイルを更新するメソッド
    #[derive(Debug, Clone)]
    enum Update {
        /// 名前の変更
        Rename(String),

        /// 説明の設定
        Description(String),

        /// 移動
        Move(MoveDestination),
    }

    impl Update {
        /// 更新するメソッドを呼び出す。
        async fn call(
            &self,
            client: &BoxClient,
            options: &UpdateItemOptions<'_>,
        ) -> BoxClientResult<File> {
            let id = FileId::new("12345");
            match self {
                Self::Rename(name) => client.rename_file(&id, name, options).await,
                Self::Description(description) => {
                    client.set_file_description(&id, description, options).await
                }
                Self::Move(destination) => client.move_file(&id, destination, options).await,
            }
        }

        /// BOXが返す、更新した属性を含むファイルのレスポンスを返す。
        fn response(&self) -> ResponseTemplate {
            let mut file = json!({
                "type": "file",
                "id": "12345",
                "etag": "2",
                "name": "Contract.pdf",
            });
            match self {
                Self::Rename(name) => file["name"] = json!(name),
                Self::Description(description) => file["description"] = json!(description),
                Self::Move(MoveDestination::Folder(folder_id)) => {
                    file["parent"] = json!({
                        "type": "folder",
                        "id": folder_id.as_ref(),
                        "etag": "0",
                        "name": "Archive",
                    });
                }
                Self::Move(MoveDestination::User(_)) => {
                    file["parent"] =
                        json!({"type": "folder", "id": "0", "etag": null, "name": "All Files"});
                }
            }
            ResponseTemplate::new(200).set_body_json(file)
        }

        /// 更新後のファイルに、更新した属性が反映されていることを確認する。
        fn assert_applied(&self, file: &File) {
            let parent_id = file.parent.as_ref().map(|p| &p.id);
            match self {
                Self::Rename(name) => assert_eq!(&file.name, name),
                Self::Description(description) => {
                    assert_eq!(file.description.as_ref(), Some(description));
                }
                Self::Move(MoveDestination::Folder(folder_id)) => {
                    assert_eq!(parent_id, Some(folder_id));
                }
                Self::Move(MoveDestination::User(_)) => {
                    assert_eq!(parent_id, Some(&FolderId::root()));
                }
            }
        }
    }

    /// 更新する属性だけをボディで送信し、`ETag`を指定した場合だけ`If-Match`ヘッダーを送信することを確認
    ///
    /// 説明を削除する空文字列と、上限の文字数の説明も送信できることを確認する。
    #[rstest]
    #[case::rename(
        Update::Rename("Renamed.pdf".to_owned()),
        json!({"name": "Renamed.pdf"}),
        None
    )]
    #[case::rename_with_etag(
        Update::Rename("Renamed.pdf".to_owned()),
        json!({"name": "Renamed.pdf"}),
        Some("1")
    )]
    #[case::description(
        Update::Description("Contract for the project".to_owned()),
        json!({"description": "Contract for the project"}),
        None
    )]
    #[case::description_with_etag(
        Update::Description("Contract for the project".to_owned()),
        json!({"description": "Contract for the project"}),
        Some("1")
    )]
    #[case::clear_description(Update::Description(String::new()), json!({"description": ""}), None)]
    #[case::max_japanese_description(
        Update::Description("あ".repeat(crate::MAX_DESCRIPTION_CHARS)),
        json!({"description": "あ".repeat(crate::MAX_DESCRIPTION_CHARS)}),
        None
    )]
    #[case::move_to_folder(
        Update::Move(MoveDestination::Folder(FolderId::new("456"))),
        json!({"parent": {"id": "456"}}),
        None
    )]
    #[case::move_to_folder_with_etag(
        Update::Move(MoveDestination::Folder(FolderId::new("456"))),
        json!({"parent": {"id": "456"}}),
        Some("1")
    )]
    #[case::move_to_user_root(
        Update::Move(MoveDestination::User(UserId::new("789"))),
        json!({"parent": {"id": "0", "user_id": "789"}}),
        None
    )]
    #[tokio::test]
    async fn test_update_file(
        #[case] update: Update,
        #[case] expected_body: serde_json::Value,
        #[case] etag: Option<&'static str>,
    ) -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("PUT"))
            .and(path(FILE_PATH))
            .and(body_json(expected_body))
            .respond_with(update.response())
            .expect(1)
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;
        let options = UpdateItemOptions { etag };

        let file = update.call(&client, &options).await?;

        assert_eq!(file.id, FileId::new("12345"));
        update.assert_applied(&file);
        assert_eq!(
            if_match_headers(&server, "PUT", FILE_PATH).await,
            vec![etag.map(str::to_owned)]
        );

        Ok(())
    }

    /// BOXが拒否する値を指定した場合は、リクエストを送信せずにエラーを返すことを確認
    ///
    /// 使用できない文字の詳細な検証は、`validate_item_name`のテストで確認する。
    #[rstest]
    #[case::empty_name(Update::Rename(String::new()), is_invalid_request_body)]
    #[case::too_long_name(Update::Rename("あ".repeat(256)), is_invalid_request_body)]
    #[case::invalid_char_name(Update::Rename("a/b".to_owned()), is_invalid_request_body)]
    #[case::too_long_description(
        Update::Description("あ".repeat(crate::MAX_DESCRIPTION_CHARS + 1)),
        is_invalid_request_body
    )]
    #[case::empty_user_id(
        Update::Move(MoveDestination::User(UserId::new(""))),
        is_invalid_argument
    )]
    #[tokio::test]
    async fn test_update_file_rejects_without_request(
        #[case] update: Update,
        #[case] is_expected_error: fn(&BoxClientError) -> bool,
    ) -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        let client = create_client(&server, short_retry(0)).await?;
        let requests_before = request_count(&server).await;

        let result = update.call(&client, &UpdateItemOptions::default()).await;

        assert!(
            result.as_ref().is_err_and(is_expected_error),
            "result: {result:?}"
        );
        assert_eq!(request_count(&server).await, requests_before);

        Ok(())
    }

    /// 更新は冪等でないため、BOXのエラーレスポンスを再試行せずにそのまま返すことを確認
    #[rstest]
    #[case::rename_name_in_use(Update::Rename("Renamed.pdf".to_owned()), 409)]
    #[case::rename_etag_mismatch(Update::Rename("Renamed.pdf".to_owned()), 412)]
    #[case::rename_internal_server_error(Update::Rename("Renamed.pdf".to_owned()), 500)]
    #[case::rename_service_unavailable(Update::Rename("Renamed.pdf".to_owned()), 503)]
    #[case::description_etag_mismatch(
        Update::Description("Contract for the project".to_owned()),
        412
    )]
    #[case::description_internal_server_error(
        Update::Description("Contract for the project".to_owned()),
        500
    )]
    #[case::description_service_unavailable(
        Update::Description("Contract for the project".to_owned()),
        503
    )]
    #[case::move_forbidden(Update::Move(MoveDestination::Folder(FolderId::new("456"))), 403)]
    #[case::move_name_in_use(Update::Move(MoveDestination::Folder(FolderId::new("456"))), 409)]
    #[case::move_etag_mismatch(Update::Move(MoveDestination::Folder(FolderId::new("456"))), 412)]
    #[case::move_internal_server_error(
        Update::Move(MoveDestination::Folder(FolderId::new("456"))),
        500
    )]
    #[tokio::test]
    async fn test_update_file_error_is_not_retried(
        #[case] update: Update,
        #[case] status: u16,
    ) -> anyhow::Result<()> {
        assert_not_retried("PUT", FILE_PATH, status, async |client: &BoxClient| {
            update.call(client, &UpdateItemOptions::default()).await
        })
        .await
    }
}

#[cfg(test)]
mod test_delete_file {
    use rstest::rstest;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    use super::*;
    use crate::{
        BoxClientError,
        test_support::{
            assert_not_retried, assert_retried_after, create_client, if_match_headers, mount_token,
            operation_blocked_response, request_count, short_retry,
        },
    };

    /// ファイルのAPIのパス
    const FILE_PATH: &str = "/2.0/files/123";

    /// `ETag`を指定した場合だけ、`If-Match`ヘッダーを送信することを確認
    #[rstest]
    #[case::without_etag(None)]
    #[case::with_etag(Some("1"))]
    #[tokio::test]
    async fn test_delete_file(#[case] etag: Option<&str>) -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("DELETE"))
            .and(path(FILE_PATH))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;

        let options = DeleteItemOptions { etag };

        client.delete_file(&FileId::new("123"), &options).await?;

        assert_eq!(
            if_match_headers(&server, "DELETE", FILE_PATH).await,
            vec![etag.map(str::to_owned)]
        );

        Ok(())
    }

    /// `ETag`に使用できない文字が含まれる場合は、リクエストを送信せずにエラーを返すことを確認
    #[tokio::test]
    async fn test_delete_file_invalid_etag() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        let client = create_client(&server, short_retry(0)).await?;
        let requests_before = request_count(&server).await;

        let result = client
            .delete_file(
                &FileId::new("123"),
                &DeleteItemOptions::default().with_etag("1\r\nX-Injected: 1"),
            )
            .await;

        assert!(
            matches!(result, Err(BoxClientError::InvalidHeaderValue(_))),
            "result: {result:?}"
        );
        assert_eq!(request_count(&server).await, requests_before);

        Ok(())
    }

    /// BOXのエラーレスポンスを、再試行せずにそのまま返すことを確認
    ///
    /// 5xxの後に再送すると、削除済みのファイルに対して404を受け取るおそれがあるため、
    /// 再試行の上限に余裕があっても再送しない。
    #[rstest]
    #[case::not_found(404)]
    #[case::etag_mismatch(412)]
    #[case::internal_server_error(500)]
    #[case::service_unavailable(503)]
    #[tokio::test]
    async fn test_delete_file_error_is_not_retried(#[case] status: u16) -> anyhow::Result<()> {
        assert_not_retried("DELETE", FILE_PATH, status, async |client: &BoxClient| {
            client
                .delete_file(&FileId::new("123"), &DeleteItemOptions::default())
                .await
        })
        .await
    }

    /// 429または他の操作によるロックで409を受け取った場合は、冪等でないリクエストとして送信しても再試行することを確認
    #[rstest]
    #[case::too_many_requests(ResponseTemplate::new(429))]
    #[case::operation_blocked_temporary(operation_blocked_response())]
    #[tokio::test]
    async fn test_delete_file_retries_request_not_processed(
        #[case] first_response: ResponseTemplate,
    ) -> anyhow::Result<()> {
        assert_retried_after(
            "DELETE",
            FILE_PATH,
            first_response,
            ResponseTemplate::new(204),
            async |client: &BoxClient| {
                client
                    .delete_file(&FileId::new("123"), &DeleteItemOptions::default())
                    .await
            },
        )
        .await?;

        Ok(())
    }
}

#[cfg(test)]
mod test_update_file_attributes {
    use serde_json::json;
    use time::macros::datetime;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_json, header, method, path},
    };

    use super::*;
    use crate::{
        OneTimePasscode, SharedLinkAccess,
        test_support::{
            assert_not_retried, create_client, is_invalid_argument, mount_token, request_count,
            short_retry,
        },
    };

    /// ファイルのAPIのパス
    const FILE_PATH: &str = "/2.0/files/123";

    /// 更新後のファイルのレスポンス
    fn file_response() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "type": "file",
            "id": "123",
            "etag": "2",
            "name": "report.pdf",
        }))
    }

    /// 指定したすべての属性と`If-Match`ヘッダーを送信することを確認
    #[tokio::test]
    async fn test_sends_all_attributes() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("PUT"))
            .and(path(FILE_PATH))
            .and(header("if-match", "1"))
            .and(body_json(json!({
                "name": "report.pdf",
                "description": "Final report",
                "parent": {"id": "456"},
                "shared_link": {
                    "access": "open",
                    "one_time_passcode": {"mode": "open"},
                },
                "lock": {
                    "access": "lock",
                    "expires_at": "2026-12-31T00:00:00Z",
                    "is_download_prevented": true,
                },
                "disposition_at": "2030-01-01T00:00:00Z",
                "permissions": {"can_download": "company"},
                "tags": ["report"],
                "collections": [],
            })))
            .respond_with(file_response())
            .expect(1)
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;
        let destination = MoveDestination::Folder(FolderId::new("456"));
        let tags = ["report"];
        let update = FileUpdate::default()
            .with_name("report.pdf")
            .with_description("Final report")
            .with_parent(&destination)
            .with_shared_link(
                SharedLinkSettings::default()
                    .with_access(SharedLinkAccess::Open)
                    .with_one_time_passcode(OneTimePasscode::Open),
            )
            .with_lock(
                FileLock::default()
                    .with_expires_at(datetime!(2026-12-31 00:00:00 UTC))
                    .with_is_download_prevented(true),
            )
            .with_disposition_at(datetime!(2030-01-01 00:00:00 UTC))
            .with_can_download(FileDownloadPermission::Company)
            .with_tags(&tags)
            .with_collections(&[]);

        let file = client
            .update_file(
                &FileId::new("123"),
                &update,
                &UpdateItemOptions::default().with_etag("1"),
            )
            .await?;

        assert_eq!(file.etag.as_deref(), Some("2"));

        Ok(())
    }

    /// 共有リンクとロックの削除をnullで送信することを確認
    #[tokio::test]
    async fn test_sends_null_to_remove() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        Mock::given(method("PUT"))
            .and(path(FILE_PATH))
            .and(body_json(json!({"shared_link": null, "lock": null})))
            .respond_with(file_response())
            .expect(1)
            .mount(&server)
            .await;
        let client = create_client(&server, short_retry(0)).await?;
        let update = FileUpdate::default()
            .with_shared_link_removed()
            .with_lock_removed();

        client
            .update_file(&FileId::new("123"), &update, &UpdateItemOptions::default())
            .await?;

        Ok(())
    }

    /// タグの数が範囲外の場合は、リクエストを送信せずにエラーを返すことを確認
    #[tokio::test]
    async fn test_rejects_empty_tags() -> anyhow::Result<()> {
        let server = MockServer::start().await;
        mount_token(&server).await;
        let client = create_client(&server, short_retry(0)).await?;
        let requests_before = request_count(&server).await;

        let result = client
            .update_file(
                &FileId::new("123"),
                &FileUpdate::default().with_tags(&[]),
                &UpdateItemOptions::default(),
            )
            .await;

        assert!(
            result.as_ref().is_err_and(is_invalid_argument),
            "result: {result:?}"
        );
        assert_eq!(request_count(&server).await, requests_before);

        Ok(())
    }

    /// 5xxを受け取った場合は、再試行せずにエラーを返すことを確認
    #[tokio::test]
    async fn test_server_error_is_not_retried() -> anyhow::Result<()> {
        assert_not_retried("PUT", FILE_PATH, 500, async |client: &BoxClient| {
            client
                .update_file(
                    &FileId::new("123"),
                    &FileUpdate::default().with_lock_removed(),
                    &UpdateItemOptions::default(),
                )
                .await
        })
        .await
    }
}
