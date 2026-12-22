import {
  ArrowLeft, ArrowRight, Bell, BellOff, Calendar, CalendarCheck, Camera, Check, CircleAlert, CircleQuestionMark,
  CircleUserRound, CreditCard, Download, Ellipsis, EllipsisVertical, Eye, EyeOff, Folder, Heart, HeartOff, House, Image, Info,
  Lock, LockOpen, Mail, MapPin, Menu, Paperclip, Pencil, Phone, Plus, Printer, RefreshCw, Search, Send, Settings, Share2,
  ShoppingCart, Smartphone, Star, StarHalf, StarOff, Trash2, TriangleAlert, Upload, User, X, type LucideIcon,
} from 'lucide-react';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import type { WidgetIcon } from '../../../core/richBlocks';

// The icons a widget can name: the drawing, and what it is called in English and Korean.
export const widgetIcons: Record<WidgetIcon, [LucideIcon, string, string]> = {
  accountCircle: [CircleUserRound, 'Account', '계정'],
  add: [Plus, 'Add', '추가'],
  arrowBack: [ArrowLeft, 'Back', '뒤로'],
  arrowForward: [ArrowRight, 'Forward', '앞으로'],
  attachFile: [Paperclip, 'Attachment', '첨부'],
  calendarToday: [Calendar, 'Calendar', '캘린더'],
  call: [Phone, 'Call', '전화'],
  camera: [Camera, 'Camera', '카메라'],
  check: [Check, 'Done', '완료'],
  close: [X, 'Close', '닫기'],
  delete: [Trash2, 'Delete', '삭제'],
  download: [Download, 'Download', '다운로드'],
  edit: [Pencil, 'Edit', '편집'],
  error: [CircleAlert, 'Error', '오류'],
  event: [CalendarCheck, 'Event', '일정'],
  favorite: [Heart, 'Favorite', '즐겨찾기'],
  favoriteOff: [HeartOff, 'Not a favorite', '즐겨찾기 아님'],
  folder: [Folder, 'Folder', '폴더'],
  help: [CircleQuestionMark, 'Help', '도움말'],
  home: [House, 'Home', '홈'],
  info: [Info, 'Information', '정보'],
  locationOn: [MapPin, 'Location', '위치'],
  lock: [Lock, 'Locked', '잠김'],
  lockOpen: [LockOpen, 'Unlocked', '잠금 해제됨'],
  mail: [Mail, 'Mail', '메일'],
  menu: [Menu, 'Menu', '메뉴'],
  moreHoriz: [Ellipsis, 'More', '더 보기'],
  moreVert: [EllipsisVertical, 'More', '더 보기'],
  notifications: [Bell, 'Notifications', '알림'],
  notificationsOff: [BellOff, 'Notifications off', '알림 꺼짐'],
  payment: [CreditCard, 'Payment', '결제'],
  person: [User, 'Person', '사람'],
  phone: [Smartphone, 'Phone', '휴대폰'],
  photo: [Image, 'Photo', '사진'],
  print: [Printer, 'Print', '인쇄'],
  refresh: [RefreshCw, 'Refresh', '새로 고침'],
  search: [Search, 'Search', '검색'],
  send: [Send, 'Send', '보내기'],
  settings: [Settings, 'Settings', '설정'],
  share: [Share2, 'Share', '공유'],
  shoppingCart: [ShoppingCart, 'Shopping cart', '장바구니'],
  star: [Star, 'Star', '별'],
  starHalf: [StarHalf, 'Half star', '반쪽 별'],
  starOff: [StarOff, 'No star', '별 없음'],
  upload: [Upload, 'Upload', '업로드'],
  visibility: [Eye, 'Visible', '표시됨'],
  visibilityOff: [EyeOff, 'Hidden', '숨김'],
  warning: [TriangleAlert, 'Warning', '경고'],
};

// Draws an icon into `target`. The result removes it, after the turn: React may be the one taking the block away.
export function mountIcon(target: HTMLElement, icon: LucideIcon): () => void {
  const root = createRoot(target);
  root.render(createElement(icon, { size: 18, strokeWidth: 1.75, 'aria-hidden': true }));
  return () => { setTimeout(() => root.unmount()); };
}
