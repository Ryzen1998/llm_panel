import React, { useState } from 'react';
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Badge } from '@/components/ui/badge';
import { Switch } from '@/components/ui/switch';
import { Checkbox } from '@/components/ui/checkbox';
import { Progress } from '@/components/ui/progress';
import { Slider } from '@/components/ui/slider';
import { Textarea } from '@/components/ui/textarea';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui/tooltip';
import { cn } from '@/lib/utils';
import { cva } from 'class-variance-authority';
import { clsx } from 'clsx';
import { Settings, Terminal } from 'lucide-react';
const pill = cva('rounded-full px-2', { variants: { tone: { good: 'bg-green-200' } } });
export default function App() {
  const [on, setOn] = useState(true), [v, setV] = useState([40]), [plan, setPlan] = useState('pro');
  React.useEffect(() => {
    const q = s => document.querySelector(s), out = [];
    setTimeout(() => { q('[role=switch]').click(); q('[role=combobox]').click(); [...document.querySelectorAll('[role=tab]')][1].click(); }, 500);
    setTimeout(() => { out.push('options ' + document.querySelectorAll('[role=option]').length); document.querySelectorAll('[role=option]')[1].click(); q('#open').click(); }, 900);
    setTimeout(() => { const d = q('[role=dialog]'); out.push('dialog ' + !!d, 'select ' + q('[role=combobox]').textContent, 'switch ' + q('[role=switch]').getAttribute('aria-checked'), 'tab ' + q('[role=tabpanel]').textContent.trim(), 'primary ' + getComputedStyle(q('#save')).backgroundColor, 'cn ' + cn('p-2', clsx('p-4')), pill({ tone: 'good' })); q('[aria-label=Close]').click(); __lpReport('CHECK ui ' + out.join(' ')); }, 1500);
  }, []);
  return <TooltipProvider><div className={cn('min-h-screen p-6 space-y-4', on && 'max-w-2xl')}>
    <Alert><Terminal className="h-4 w-4" /><AlertTitle>Heads up</AlertTitle><AlertDescription>Everything here is built in.</AlertDescription></Alert>
    <Card><CardHeader><CardTitle>Account <Badge variant="secondary">New</Badge></CardTitle><CardDescription>Change your settings.</CardDescription></CardHeader><CardContent className="space-y-4">
      <div className="space-y-2"><Label htmlFor="n">Name</Label><Input id="n" placeholder="Your name" /></div>
      <Select value={plan} onValueChange={setPlan}><SelectTrigger className="w-[180px]"><SelectValue placeholder="Plan" /></SelectTrigger><SelectContent><SelectItem value="free">Free</SelectItem><SelectItem value="team">Team</SelectItem><SelectItem value="pro">Pro</SelectItem></SelectContent></Select>
      <div className="flex items-center gap-3"><Switch checked={on} onCheckedChange={setOn} /><Checkbox defaultChecked /><Label>Emails</Label></div>
      <Slider value={v} onValueChange={setV} max={100} /><Progress value={v[0]} /><Textarea placeholder="Notes" />
      <Tabs defaultValue="a"><TabsList><TabsTrigger value="a">Usage</TabsTrigger><TabsTrigger value="b">Bills</TabsTrigger></TabsList><TabsContent value="a">Usage here</TabsContent><TabsContent value="b"><Table><TableHeader><TableRow><TableHead>Bill</TableHead></TableRow></TableHeader><TableBody><TableRow><TableCell>12</TableCell></TableRow></TableBody></Table></TabsContent></Tabs>
    </CardContent><CardFooter className="gap-2"><Button id="save">Save</Button><Button variant="outline"><Settings /> More</Button><Button variant="destructive" size="sm">Delete</Button>
      <Dialog><DialogTrigger asChild><Button id="open" variant="ghost">Open</Button></DialogTrigger><DialogContent><DialogHeader><DialogTitle>Sure?</DialogTitle><DialogDescription>It can't be undone.</DialogDescription></DialogHeader><DialogFooter><Button>Yes</Button></DialogFooter></DialogContent></Dialog>
      <Tooltip><TooltipTrigger asChild><Button variant="link">Help</Button></TooltipTrigger><TooltipContent>Help text</TooltipContent></Tooltip></CardFooter></Card>
  </div></TooltipProvider>;
}
