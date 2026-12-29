// 推送只带定位信息和首句，不缓存会话、页面或原件。
self.addEventListener('push',event=>{
  const {title,body,goal_id,message_id,group_id}=event.data.json()
  const query=new URLSearchParams({goal:goal_id||''})
  if(message_id)query.set('message',message_id)
  else if(group_id)query.set('group',group_id)
  event.waitUntil(self.registration.showNotification(title,{body,tag:message_id||group_id,data:'/?'+query}))
})
self.addEventListener('notificationclick',event=>{
  event.notification.close()
  event.waitUntil(self.clients.openWindow(event.notification.data))
})
