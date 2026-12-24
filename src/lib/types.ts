export interface Note {
  id: string;
  title: string;
  body: string;
  pinned: boolean;
  locked: boolean;
  folder_id: string | null;
  tags: string[];
  created_at: string;
  modified_at: string;
}

export interface Folder {
  id: string;
  name: string;
  parent_id: string | null;
}
